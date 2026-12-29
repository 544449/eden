//! The map view's
//! weather. [`MapWeather`] lives on `MapClock` and is ticked once per aimed
//! frame on the world's clock (`MapClock::weather_tick`): no time passes
//! while the world is frozen or a shot holds its time, so a held headless
//! shot draws the weather it started with (off by default: none).
//!
//! The world UI hands over its inputs (`MapView::aim`, `map_view::camera`):
//! the Options rows (`weather_doc::rows`), the session's map ([`map_area`]), whether a
//! loading screen or the world map covers the view, and the typed
//! `/weather` / `/climate` commands, whose lines go back to the chat.
//!
//! [`MapWeather::applied`] is read in `map_view::upload::apply_environment`.
//!
//! The headless shots have no world UI; [`WEATHER_ENV`] starts a condition
//! there, settled.
//!
//! The precipitation's particles and their draw ([`precip_draw`]),
//! stepped on the same clock.
//!
//! Eden-original glue; the rules are `eden_client::weather`'s.

use std::time::Instant;

use eden_client::maps::world_map::tables::MapTables;
use eden_client::ui_missions::MissionNames;
use eden_client::weather::climate::ClimateProfile;
use eden_client::weather::command::Command;
use eden_client::weather::condition::Condition;
use eden_client::weather::wind::{ClientWind, SharedWind, WindClock};
use eden_client::weather::{
    Lcg, MapArea, MapContext, TickInput, Weather, WeatherFrame, WeatherPrefs, WeatherRows,
};

use eden_base::saved_file::Held;
use eden_mapdraw::weather_doc::document_path;
#[cfg(test)]
use eden_mapdraw::weather_doc::rows;

use eden_mapdraw::weather_doc::load_document_from;

use eden_mapdraw::weather_doc::save_document_to;

pub mod precip_draw;

/// The change in the overcast below which the environment is not handed to
/// the passes again (as `HAZE_EPSILON` holds the zone haze): the easing is
/// exponential and creeps for seconds after it stops showing.
pub const OVERCAST_STEP: f32 = 1e-3;

/// A falling snow's rings on the water, as a share of its intensity (`untuned`:
/// a flake disturbs less than a drop).
pub const SNOW_ON_WATER: f32 = 0.5;

/// `untuned`: the falling rain's drop density (`Precipitation::density`, the
/// condition's percent over 100 × its share) that rings the puddles and the
/// water fully: Heavy Rain's 70 %. Light Rain (5 %) rings 1/14 of it, Fog's
/// drizzle (2 %) 1/35.
pub const RAIN_FULL_DENSITY: f32 = 0.7;

/// The mirrored sky's rows and the sky (its source and ramp's address)
/// they were read from.
type SkyRows = (
    (eden_client::map_content::sky::SkySource, usize),
    Option<[[f32; 3]; 3]>,
);

/// The weather's state, its random source and settings, and what the
/// passes were last handed.
#[derive(Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts about the view, not a mode"
)]
pub struct MapWeather {
    state: Weather,
    rng: Lcg,
    prefs: WeatherPrefs,
    /// The Options rows last applied (applied on a change only, so a
    /// command's `auto_weather` survives the next frame).
    rows: Option<WeatherRows>,
    /// The session's map, `None` outside a session.
    map: Option<MapContext>,
    /// No loading screen shows.
    loaded: bool,
    /// The world map covers the view: the condition's sounds pause.
    /// The weather itself runs on under it, as the client's world does
    /// (`eden_client::weather::TickInput::loaded`).
    world_map_shown: bool,
    /// The map's sky loaded (`MapContent::sky`). A **failed-load guard**,
    /// not the indoor rule: no retail map is without a sky, dungeons included.
    /// The indoor rule is [`eden_client::weather::climate::sheltered`].
    outdoors: bool,
    /// The instant of the last tick.
    last: Option<Instant>,
    /// The last tick's frame.
    frame: WeatherFrame,
    /// The overcast the passes were last handed (0: the defaults').
    applied: f32,
    /// The dust tint's strength the passes were last handed.
    applied_tint: f32,
    /// The last tick's time step, seconds (0 on a held or frozen clock).
    dt: f32,
    /// The falling particles and their draw.
    precip: precip_draw::PrecipDraw,
    /// The weather's own clock, seconds (the ripples; it stands
    /// still on a held or frozen clock).
    seconds: f32,
    /// Thunder (strikes and claps) and the condition sounds
    /// (GWToolbox's), each on its own draws.
    /// Per showing condition, at its share of the cross-fade
    /// (`eden_client::weather::voices`).
    voices: eden_client::weather::voices::WeatherVoices,
    thunder_rng: Lcg,
    sound_rng: Lcg,
    /// The flash the passes were last handed.
    applied_flash: f32,
    /// Claps due since the audio last took them, each with its gain.
    claps: Vec<(eden_client::weather::thunder::Strike, f32)>,
    /// Condition sounds due since then, each with its gain.
    sound_plays: Vec<(eden_client::weather::sounds::ConditionSound, f32)>,
    /// The mirrored sky's rows, kept for the sky (its source and
    /// ramp's address) they were read from.
    sky_rows: Option<SkyRows>,
    /// The shared wind's clock, on the
    /// weather's (held or frozen: no time passes; `EDEN_WEATHER_T` sets it).
    wind_clock: WindClock,
    /// The map's own wind, what the shared wind starts from (`aim_map`
    /// hands it every frame before the tick).
    client_wind: ClientWind,
    /// This tick's shared wind; `None` while the frame shows no condition.
    wind: Option<SharedWind>,
    /// The weather's light on the water last handed
    /// ([`MapWeather::set_water_light`]); `None`: the colours as authored.
    water_light: Option<[f32; 3]>,
    /// (dev, headless): this weather's clock runs on a held
    /// shot ([`shot_weather`] under `EDEN_WEATHER_FRAME`).
    runs_held: bool,
    /// `/weather clear` ran: the sounds still playing stop
    /// ([`MapWeather::take_silence`]).
    silence: bool,
    /// Whether the document's file did not read: then not saved over.
    held: Held,
    /// The document's file, from the first rows on (`weather_doc::document_path`).
    file: Option<std::path::PathBuf>,
    /// The condition the file has as `active`.
    saved: Option<usize>,
    /// A map loaded since the last tick ([`MapWeather::forget_precipitation`]).
    arriving: bool,
}

impl Default for MapWeather {
    fn default() -> Self {
        Self {
            state: Weather::default(),
            rng: Lcg::default(),
            prefs: WeatherPrefs::default(),
            rows: None,
            map: None,
            loaded: true,
            world_map_shown: false,
            outdoors: true,
            last: None,
            frame: WeatherFrame::CLEAR,
            applied: 0.0,
            applied_tint: 0.0,
            dt: 0.0,
            precip: precip_draw::PrecipDraw::default(),
            seconds: 0.0,
            voices: eden_client::weather::voices::WeatherVoices::default(),
            thunder_rng: Lcg(0x7_4d3a),
            sound_rng: Lcg(0x5_0bd5),
            applied_flash: 0.0,
            claps: Vec::new(),
            sound_plays: Vec::new(),
            sky_rows: None,
            wind_clock: WindClock::default(),
            client_wind: ClientWind::default(),
            wind: None,
            water_light: None,
            runs_held: false,
            silence: false,
            held: Held::default(),
            file: None,
            saved: None,
            arriving: false,
        }
    }
}

impl MapWeather {
    /// The Options rows, applied when they changed.
    pub fn set_rows(&mut self, rows: WeatherRows) {
        // GWToolbox's document first (`LoadSettings`),
        // then the rows over it.
        let first = self.rows.is_none();
        if first {
            self.file = self.file.take().or_else(document_path);
            if let Some(path) = &self.file {
                load_document_from(path, &mut self.prefs, &mut self.held);
            }
            self.saved = self.prefs.active;
        }
        if self.rows != Some(rows) {
            // The climate boxes (GWToolbox 1537-1557).
            let forced = eden_client::weather::rows_forced(
                self.rows.as_ref(),
                &rows,
                self.state.forced_climate(),
            );
            self.rows = Some(rows);
            self.prefs.apply_rows(&rows);
            self.state.set_forced(forced);
            self.prefs.auto_weather |= forced.is_some();
            if !first {
                self.save_choice();
            }
        }
    }

    /// The weather window's edited lists: the rows
    /// over them again (they win, as they were written with the edit), the
    /// showing condition kept by name, the document saved (`SaveSettings`).
    pub fn set_document(&mut self, conditions: Vec<Condition>, climates: Vec<ClimateProfile>) {
        let active = self
            .prefs
            .active
            .and_then(|i| self.prefs.conditions.get(i))
            .map(|c| c.name.clone());
        self.prefs.conditions = conditions;
        self.prefs.climates = climates;
        self.prefs.active = active.and_then(|name| self.prefs.find(&name));
        if let Some(rows) = self.rows {
            self.prefs.apply_rows(&rows);
        }
        self.save();
    }

    /// `SaveSettings`: the document written, unless its file is held.
    fn save(&mut self) {
        if let Some(path) = &self.file
            && save_document_to(path, &self.prefs, &mut self.held)
        {
            self.saved = self.prefs.active;
        }
    }

    /// After a player's change: the condition shown (or none) written when
    /// the file has another. Not under automatic weather: that condition is a
    /// roll's, and the next start rolls anew. GWToolbox saves its `active`
    /// flags with all its settings.
    fn save_choice(&mut self) {
        if !self.prefs.auto_weather && self.prefs.active != self.saved {
            self.save();
        }
    }

    /// "follow map" and the forced climate as the
    /// state has them (a command may have changed them), for their rows.
    pub fn rows_back(&self) -> (bool, Option<eden_client::weather::Climate>) {
        eden_client::weather::rows_back(&self.prefs, &self.state)
    }

    /// The session's map (`GW::Map::GetMapID()`); its `AreaInfo` row from
    /// `area`, asked on a change only. A map with no row has no climate.
    pub fn set_map(&mut self, map: Option<u32>, area: impl FnOnce(u32) -> Option<MapArea>) {
        if self.map.map(|m| m.map_id) != map {
            self.map = map.map(|map_id| MapContext {
                map_id,
                area: area(map_id),
            });
        }
    }

    /// Whether the map is loaded (no loading screen) and the world map
    /// covers the view.
    pub const fn set_view(&mut self, loaded: bool, world_map_shown: bool) {
        self.loaded = loaded;
        self.world_map_shown = world_map_shown;
    }

    /// Whether the map's sky loaded (`outdoors`, the failed-load
    /// guard).
    pub const fn set_outdoors(&mut self, outdoors: bool) {
        self.outdoors = outdoors;
    }

    /// Whether this map takes any weather: its sky loaded, and it is not
    /// one of GWToolbox's no-sky maps (`climate::sheltered`: dungeons, the
    /// Depths of Tyria, The Deep, Urgoz's Warren), for the manual condition as
    /// for the automatic one. Not weathered: its ticks pass as a loading
    /// screen's (the cross-fade resets and nothing shows), and no occlusion
    /// map, surface level or fog is handed on.
    fn weathered(&self) -> bool {
        self.outdoors
            && !self.map.as_ref().is_some_and(|m| {
                eden_client::weather::climate::sheltered(m.map_id, m.area.as_ref())
            })
    }

    /// `/weather` or `/climate`, acted on; its lines.
    pub fn command(&mut self, command: &Command) -> Vec<String> {
        let lines = self
            .state
            .command(&mut self.prefs, command, self.map.as_ref());
        self.save_choice();
        lines
    }

    /// The weather window's `active` box (`WeatherModule.cpp` 1399-1401):
    /// condition `name` shown now, the rest off; unticked, none. A disabled
    /// or unknown one changes nothing.
    pub fn activate(&mut self, name: &str, on: bool) {
        if let Some(i) = self.prefs.find(name) {
            let _ = eden_client::weather::Weather::set_condition(&mut self.prefs, i, on);
            self.save_choice();
        }
    }

    /// The condition shown now, by name (`None`: clear).
    pub fn showing(&self) -> Option<String> {
        self.prefs
            .active
            .and_then(|i| self.prefs.conditions.get(i))
            .map(|c| c.name.clone())
    }

    /// Whether the weather is on (its master switch): its schedule and its
    /// easing need frames, as the water does, so the view keeps aiming and
    /// repainting (`MapView`'s `animated`). Off: no frame is asked for.
    pub const fn running(&self) -> bool {
        self.prefs.enabled
    }

    /// One tick at `now`; `running` false (frozen, or a held shot) passes no
    /// time. Returns whether the overcast moved past [`OVERCAST_STEP`] from
    /// the one last handed to the passes, or to or from none, recording it
    /// as handed when it did.
    #[allow(clippy::float_cmp, reason = "exact change detection of applied values")]
    pub fn tick(&mut self, now: Instant, running: bool) -> bool {
        let dt = match (self.last, running || self.runs_held) {
            (Some(last), true) => now.duration_since(last).as_secs_f32(),
            _ => 0.0,
        };
        self.last = Some(now);
        self.dt = dt;
        // Wrapped well before f32 loses the ripples' resolution.
        self.seconds = (self.seconds + dt) % 3600.0;
        // The first tick on a new map passes as a loading screen's, whether or
        // not one ticked: the condition starts there as if just picked, its
        // heading rolled near that map's wind, on dry ground.
        let arriving = std::mem::take(&mut self.arriving);
        if arriving {
            self.state.dry();
        }
        let input = TickInput {
            dt,
            map: self.map,
            // A map that takes no weather ticks as a loading screen does.
            loaded: self.loaded && self.weathered() && !arriving,
            // A storm's heading is rolled near the map's own.
            wind_azimuth: self
                .client_wind
                .azimuth
                .filter(|_| self.client_wind.force > 0.0),
        };
        self.frame = self.state.tick(&mut self.prefs, &input, &mut self.rng);
        if self.state.take_cleared() {
            // `/weather clear`: what falls, sounds or flashes ends with it.
            self.precip.drop_falling();
            self.voices = eden_client::weather::voices::WeatherVoices::default();
            self.claps.clear();
            self.sound_plays.clear();
            self.silence = true;
        }
        self.wind = self.wind_clock.step(dt, &self.frame, self.client_wind);
        let (overcast, held) = (self.frame.overcast, self.applied);
        let moved = (overcast - held).abs() > OVERCAST_STEP || (overcast == 0.0) != (held == 0.0);
        if moved {
            self.applied = overcast;
        }
        // A dust condition's tint eases with the cross-fade, as the
        // overcast does.
        // Thunder and the condition sounds, per showing condition
        // at its share (`eden_client::weather::
        // voices`): the outgoing one's go on through a switch, softer, until
        // its share is 0. Sounds: cleared while off or loading, paused under
        // the world map; the flash re-applied while it fades.
        let gate = {
            use eden_client::weather::voices::VoiceGate;
            if !self.prefs.enabled || !input.loaded {
                VoiceGate::Reset
            } else if self.world_map_shown {
                VoiceGate::Hidden
            } else {
                VoiceGate::Live
            }
        };
        let layers: Vec<eden_client::weather::voices::VoiceLayer<'_>> = self
            .frame
            .layers()
            .filter_map(|layer| {
                let condition = layer.condition?;
                Some(eden_client::weather::voices::VoiceLayer {
                    condition,
                    share: layer.intensity,
                    settings: self.prefs.conditions.get(condition)?,
                })
            })
            .collect();
        let step = self.voices.step(
            dt,
            &layers,
            gate,
            (&mut self.thunder_rng, &mut self.sound_rng),
        );
        for (strike, gain) in &step.strikes {
            tracing::info!(
                metres = strike.metres,
                clap_in_s = eden_client::weather::thunder::clap_delay(strike.metres),
                file = strike.sound,
                gain,
                "thunder: strike"
            );
        }
        self.claps.extend(step.claps);
        self.sound_plays.extend(step.sounds);
        let flash = self.voices.flash();
        let flash_moved = flash != self.applied_flash;
        self.applied_flash = flash;
        let tint = self.frame.light_tint.map_or(0.0, |t| t.amount);
        let tint_moved = (tint - self.applied_tint).abs() > OVERCAST_STEP
            || (tint == 0.0) != (self.applied_tint == 0.0);
        if tint_moved {
            self.applied_tint = tint;
        }
        moved || tint_moved || flash_moved
    }

    /// Shared wind: the map's own wind (`MapWind`'s record), read from the
    /// next tick on.
    pub fn set_client_wind(&mut self, client: ClientWind) {
        self.client_wind = client;
    }

    /// Shared wind: this tick's, `None` while the weather shows nothing
    /// (off, a sheltered map, the pregame). Every consumer keeps today's
    /// path on `None`.
    pub const fn wind(&self) -> Option<SharedWind> {
        self.wind
    }

    /// Whether the map's own rain and snow stop this frame: a condition
    /// shows, whichever, and the row is on.
    pub const fn hides_map_own(&self) -> bool {
        self.prefs.hide_map_own && self.frame.condition.is_some()
    }

    /// The last frame at the overcast last handed to the passes: what the
    /// environment and the sky's rim are drawn with.
    pub fn applied(&self) -> WeatherFrame {
        WeatherFrame {
            overcast: self.applied,
            light_tint: self
                .frame
                .light_tint
                .map(|t| eden_client::weather::LightTint {
                    amount: self.applied_tint,
                    ..t
                }),
            flash: self.applied_flash,
            ..self.frame
        }
    }

    /// A load put the defaults' environment back in every pass
    /// (`MapClock::forget_zones`): no overcast is handed.
    pub const fn forget(&mut self) {
        self.applied = 0.0;
        self.applied_tint = 0.0;
        self.applied_flash = 0.0;
        self.water_light = None;
    }

    /// A map was (re)loaded onto the scene: the precipitation's atlases
    /// and ground go with the old one, and the condition starts again on the
    /// new one. A weather that never ticked (a shot's settled one) stays.
    pub fn forget_precipitation(&mut self) {
        self.precip.forget();
        self.arriving = self.last.is_some();
        // The rows were read from the old map's sky, keyed on its ramp's
        // address, which a later map's ramp may reuse.
        self.sky_rows = None;
    }

    /// This frame's precipitation on `scene` (nothing, at no cost, while
    /// none falls or lies), stepped by the last tick's time step, on the
    /// occlusion map's heights where it has them. `dim`: the share of their
    /// colour sprites lose at this hour (`crate::day_clock::DayClock::dim`); a
    /// lightning flash gives it back as it brightens the ambient light
    /// (`overcast::light`).
    pub fn draw_precipitation(
        &mut self,
        (file_id, pick, occlusion): (
            u32,
            Option<&eden_client::pick::MapPick>,
            &[std::sync::Arc<eden_render::shadow::occlusion::OcclusionHeights>],
        ),
        scene: &mut eden_render::Scene,
        view: precip_draw::PrecipView,
        dim: f32,
    ) {
        // A dust condition's drops are dust streaks, with its band.
        // The frame's condition's and, through a switch, the
        // outgoing one's.
        let dusty = |i: Option<usize>| {
            i.and_then(|i| self.prefs.conditions.get(i))
                .is_some_and(|c| c.deposit == eden_client::weather::Deposit::Dust)
        };
        let airborne_dust = [
            dusty(self.frame.condition),
            dusty(self.frame.outgoing.map(|o| o.condition)),
        ];
        self.precip.draw(
            (&self.frame, self.wind.as_ref()),
            (file_id, self.dt, pick, occlusion),
            airborne_dust,
            scene,
            view,
            1.0 - ((1.0 - dim) * 2.0f32.mul_add(self.applied_flash, 1.0)).min(1.0),
        );
    }

    /// The weather source only: the frame's levels on surfaces. Frost: light under a falling
    /// snow (`0.25 ×` its intensity, `untuned`); none from a falling ash.
    pub fn surface_terms(&self) -> eden_render::shadow::surface::SurfaceTerms {
        use eden_client::weather::Precip;
        // Nothing lies on a map that takes no weather.
        if !self.weathered() {
            return eden_render::shadow::surface::SurfaceTerms::default();
        }
        let f = &self.frame;
        // Through a switch, both conditions' at their shares.
        let falling = |kind: Precip| -> f32 {
            f.layers()
                .filter(|l| l.precipitation.is_some_and(|p| p.kind == kind))
                .map(|l| l.intensity)
                .sum()
        };
        let snow_falling = if f.snow_cover > 0.0 {
            falling(Precip::Snow)
        } else {
            0.0
        };
        eden_render::shadow::surface::SurfaceTerms {
            wet: f.wetness,
            snow: f.snow_cover,
            dust: f.dust,
            frost: 0.25 * snow_falling,
            rain: self.rain_rate(),
            time: self.seconds,
            sky: None,
            overcast: self.applied,
        }
    }

    /// How hard the falling weather rings the water, `0..=1` (`water.frag`'s
    /// `game_ripples`). Rain: its rate, as the puddles' ([`Self::rain_rate`]).
    /// Snow (a snow-depositing condition, not dust or ash): [`SNOW_ON_WATER`]
    /// of its intensity; the puddles keep none under snow. GWToolbox leaves a
    /// settled flake on the ground for snow and has no water term; the client
    /// has no weather. 0 on a map that takes none.
    pub fn water_rings(&self) -> f32 {
        use eden_client::weather::{Deposit, Precip};
        if !self.weathered() {
            return 0.0;
        }
        // Through a switch, both conditions' at their shares.
        let snow: f32 = self
            .frame
            .layers()
            .filter(|f| f.precipitation.is_some_and(|p| p.kind == Precip::Snow))
            .filter(|f| {
                f.condition
                    .and_then(|i| self.prefs.conditions.get(i))
                    .is_some_and(|c| c.deposit == Deposit::Snow)
            })
            .map(|f| SNOW_ON_WATER * f.intensity)
            .sum();
        self.rain_rate() + snow
    }

    /// How fast the falling rain rings the puddles and the water, `0..=1`: the
    /// rain's drop density over [`RAIN_FULL_DENSITY`], both conditions' through
    /// a switch (each density already at its share, so it ramps with the
    /// cross-fade), not the share alone (a drizzle does not ring them fully
    /// once settled). 0 on a map that takes no weather.
    pub fn rain_rate(&self) -> f32 {
        use eden_client::weather::Precip;
        if !self.weathered() {
            return 0.0;
        }
        let density: f32 = self
            .frame
            .layers()
            .filter_map(|f| f.precipitation)
            .filter(|p| p.kind == Precip::Rain)
            .map(|p| p.density)
            .sum();
        (density / RAIN_FULL_DENSITY).clamp(0.0, 1.0)
    }

    /// Records `light`, the weather's light on the water
    /// (`map_view::upload::apply_environment`), and whether it differs from
    /// the one last handed (bit for bit).
    pub fn set_water_light(&mut self, light: Option<[f32; 3]>) -> bool {
        let bits = |l: Option<[f32; 3]>| l.map(|l| l.map(f32::to_bits));
        let moved = bits(light) != bits(self.water_light);
        self.water_light = light;
        moved
    }

    /// The weather's light on the water last handed, `None` for
    /// the colours as authored.
    pub const fn water_light(&self) -> Option<[f32; 3]> {
        self.water_light
    }

    /// The air's fog this frame over the ground at `base_z`
    /// (the focus's), from the showing condition's
    /// (`eden_client::weather::air`) at the cross-fade; drifting on the
    /// wind's heading (`untuned`: taken as a world heading). `None` while
    /// off or for a condition with no fog: no pass.
    pub fn fog_terms(&self, base_z: f32) -> Option<eden_render::fog::FogTerms> {
        // Through a switch, both conditions' airs, mixed by their
        // shares (the densities, already at their shares, added).
        let mut layers = self.frame.layers();
        let own = layers.next().and_then(|f| self.layer_fog(&f, base_z));
        let outgoing = layers.next().and_then(|f| self.layer_fog(&f, base_z));
        match (own, outgoing) {
            (Some((a, wa)), Some((b, wb))) => Some(mix_fog(&b, &a, wa / (wa + wb))),
            (own, outgoing) => own.or(outgoing).map(|(terms, _)| terms),
        }
    }

    /// One condition's air (`f`, a single layer of the frame) and its share;
    /// `None` for no condition, no air or a zero share.
    fn layer_fog(
        &self,
        f: &WeatherFrame,
        base_z: f32,
    ) -> Option<(eden_render::fog::FogTerms, f32)> {
        use eden_client::weather::air;
        let condition = f.condition.and_then(|i| self.prefs.conditions.get(i))?;
        let intensity = f.intensity.clamp(0.0, 1.0);
        if intensity <= 0.0 {
            return None;
        }
        // A rain or snow with no air of its own takes its veil, as thick as its
        // drops are dense (each at its share, so it ramps).
        let (air, thickness) = if let Some(air) = air::air(condition) {
            (air, intensity)
        } else {
            let veil = air::veil(condition)?;
            let share = air::veil_share(f.precipitation.map_or(0.0, |p| p.density));
            if share <= 0.0 {
                return None;
            }
            (veil, share)
        };
        // The composed heading, the gusts' travel and the
        // composed strength (never below the map's own); a
        // camera-relative condition (GWToolbox's checkbox, no preset) keeps
        // the condition's heading, the weather's clock and its strength.
        let (dir, travel, strength) = match self.wind.filter(|_| !f.wind.camera_relative) {
            Some(wind) => (wind.dir, wind.travel, wind.strength),
            None => (
                eden_client::weather::precip::heading_dir(f.wind.heading_degrees),
                self.seconds,
                f.wind.strength,
            ),
        };
        let [cos, sin] = dir;
        let terms = eden_render::fog::FogTerms {
            density: 3.0 / air.visibility.max(1.0) * thickness,
            falloff: air.falloff,
            base_z,
            // Every air is the zone haze, as the
            // client's only air colour is (`eden_client::weather::air`).
            tint: [0.0; 3],
            tint_mix: 0.0,
            noise: air.noise,
            wind: [cos * air.drift, sin * air.drift],
            time: travel,
            sun: air.sun,
            volume_sun: air.volume_sun,
            wind_strength: strength.max(air.volume_wind).clamp(0.0, 1.0),
            volumetric: self.prefs.volumetric,
            billow_warp: air.billow_warp,
            billow_contrast: air.billow_contrast,
            billow_rise: air.billow_rise,
        };
        Some((terms, intensity))
    }

    /// The sky a wet surface mirrors on `sky` under `blend` (its
    /// heaviest selected sky, else the defaults'), read again only when that
    /// sky changes ([`sky_rows`]).
    pub fn mirrored_sky(
        &mut self,
        sky: &eden_client::map_content::sky::MapSky,
        blend: Option<&eden_client::map_content::sky::SkyBlend>,
    ) -> Option<[[f32; 3]; 3]> {
        let source = blend.and_then(|b| b.skies[0]).map_or(
            eden_client::map_content::sky::SkySource::Defaults,
            |(source, _)| source,
        );
        let ramp = sky
            .sky_layers(source)
            .and_then(|layers| layers.ramp)
            .map_or(0, |ramp| ramp.rgba.as_ptr().addr());
        let key = (source, ramp);
        match self.sky_rows {
            Some((held, rows)) if held == key => rows,
            _ => {
                let rows = sky_rows(sky, source);
                self.sky_rows = Some((key, rows));
                rows
            }
        }
    }

    /// The claps that arrived since the last call, for the
    /// audio, each with its gain (its condition's share).
    pub fn take_claps(&mut self) -> Vec<(eden_client::weather::thunder::Strike, f32)> {
        std::mem::take(&mut self.claps)
    }

    /// The condition sounds due since the last call, for the audio,
    /// each with its gain (as [`Self::take_claps`]).
    pub fn take_sounds(&mut self) -> Vec<(eden_client::weather::sounds::ConditionSound, f32)> {
        std::mem::take(&mut self.sound_plays)
    }

    /// Whether `/weather clear` ran since the last call: the audio stops
    /// the weather's sounds still playing.
    pub const fn take_silence(&mut self) -> bool {
        std::mem::replace(&mut self.silence, false)
    }

    /// Whether the frame needs the occlusion map: something
    /// falls, or lies on surfaces. Off: never.
    pub fn wants_occlusion(&self) -> bool {
        let f = &self.frame;
        self.weathered()
            && (f.precipitation.is_some() || f.wetness > 0.0 || f.snow_cover > 0.0 || f.dust > 0.0)
    }

    /// [`WEATHER_ENV`]'s start: the weather on, condition `name` (ASCII
    /// case-insensitive, as `/weather` matches) enabled, active and settled
    /// (`Weather::settled`), so the first tick on a held clock hands its
    /// overcast. `None` for an unknown name.
    #[cfg(any(test, feature = "test-support"))]
    pub fn settled(name: &str) -> Option<Self> {
        Self::settled_at(name, None)
    }

    /// [`WEATHER_ENV`]'s start (`Self::settled`), with the condition's deposit
    /// level at `level` when given (`EDEN_WEATHER_WET`): the surfaces settle there.
    pub fn settled_at(name: &str, level: Option<f32>) -> Option<Self> {
        let mut prefs = WeatherPrefs {
            enabled: true,
            ..WeatherPrefs::default()
        };
        let index = prefs.find(name.trim())?;
        let condition = prefs.conditions.get_mut(index)?;
        condition.enabled = true;
        if let Some(level) = level {
            condition.deposit_level = level.clamp(0.0, 1.0);
        }
        prefs.active = Some(index);
        let state = Weather::settled(&prefs, index)?;
        Some(Self {
            state,
            prefs,
            ..Self::default()
        })
    }
}

/// `EDEN_WEATHER=<condition>` (a dev switch), read by the headless shots only
/// (`EDEN_SHOT`, `EDEN_UI_INGAME_SHOT`): the shot draws that condition settled
/// ([`MapWeather::settled_at`]); a held clock passes no time, so it could not
/// ease in. Unset, or a name no condition has: the weather stays off and the
/// shot is today's.
pub const WEATHER_ENV: &str = "EDEN_WEATHER";

/// [`WEATHER_ENV`]'s weather, when it names a condition.
pub fn shot_weather() -> Option<MapWeather> {
    let name = std::env::var(WEATHER_ENV).ok()?;
    // `EDEN_WEATHER_WET=<0..1>` (dev, headless shots only): the surfaces
    // settle at that level of the condition's deposit, not its own.
    let level = std::env::var("EDEN_WEATHER_WET")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite());
    let mut weather = MapWeather::settled_at(&name, level);
    if let Some(w) = weather.as_mut() {
        w.precip.waits = true;
        // A weather that starts mid-run (`EDEN_WEATHER_FRAME`)
        // runs its own clock from there, as in the window, so the run sees
        // what follows the start (the props' fade); the shot's other clocks
        // stay held.
        w.runs_held = std::env::var_os(eden_base::run_env::WEATHER_FRAME_ENV).is_some();
        // `EDEN_WEATHER_VOLUMETRIC=1` (dev, headless shots only): the
        // Options row "Volumetric fog".
        w.prefs.volumetric =
            std::env::var("EDEN_WEATHER_VOLUMETRIC").is_ok_and(|v| v.trim() == "1");
        // `EDEN_WEATHER_T=<seconds>` (dev, headless shots only)
        // starts the weather's clock there, so held shots a few seconds
        // apart show the fog's drift. Unset: 0, as before.
        if let Some(t) = std::env::var("EDEN_WEATHER_T")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|t| t.is_finite())
        {
            w.seconds = t.rem_euclid(3600.0);
            // The settled condition's own strength (`sin(tilt)`, cross-fade
            // 1) seeds the front, so held frames apart show it move.
            let strength = w
                .prefs
                .active
                .and_then(|i| w.prefs.conditions.get(i))
                .map_or(0.0, |c| c.wind_tilt.to_radians().sin());
            w.wind_clock = WindClock::at(f64::from(w.seconds), strength);
        }
        // `EDEN_WEATHER_COMMAND=<words>` (dev, headless shots only): a
        // `/weather <words>` on the settled weather before the first frame.
        if let Ok(words) = std::env::var("EDEN_WEATHER_COMMAND") {
            let args = words.split_whitespace().map(str::to_owned).collect();
            for line in w.command(&Command::Weather(args)) {
                eden_base::report(&format_args!("EDEN_WEATHER_COMMAND={words}: {line}"));
            }
        }
    }
    let outcome = if weather.is_some() {
        "the weather on, settled"
    } else {
        "no such condition; the weather stays off"
    };
    eden_base::report(&format_args!("{WEATHER_ENV}={name}: {outcome}"));
    weather
}

/// Two conditions' airs through a switch: `to`'s
/// share of the way from `from` (each field mixed; the densities, each
/// already at its share, added; the base, clock and switch shared).
fn mix_fog(
    from: &eden_render::fog::FogTerms,
    to: &eden_render::fog::FogTerms,
    share: f32,
) -> eden_render::fog::FogTerms {
    let mix = |a: f32, b: f32| (b - a).mul_add(share, a);
    eden_render::fog::FogTerms {
        density: from.density + to.density,
        falloff: mix(from.falloff, to.falloff),
        tint: mix_array(from.tint, to.tint, share),
        tint_mix: mix(from.tint_mix, to.tint_mix),
        noise: mix(from.noise, to.noise),
        wind: mix_array(from.wind, to.wind, share),
        sun: mix(from.sun, to.sun),
        volume_sun: mix(from.volume_sun, to.volume_sun),
        wind_strength: mix(from.wind_strength, to.wind_strength),
        billow_warp: mix(from.billow_warp, to.billow_warp),
        billow_contrast: mix(from.billow_contrast, to.billow_contrast),
        billow_rise: mix(from.billow_rise, to.billow_rise),
        ..*to
    }
}

/// `from` moved `share` of the way to `to`, element by element.
fn mix_array<const N: usize>(from: [f32; N], to: [f32; N], share: f32) -> [f32; N] {
    let mut out = from;
    for (o, to) in out.iter_mut().zip(to) {
        *o = (to - *o).mul_add(share, *o);
    }
    out
}

/// The sky a wet surface mirrors (`SurfaceTerms::sky`) for `source`:
/// its ramp at `v` 0.5, 0.25 and 0 (the shell's ramp `v`: ~22.5 degrees up the
/// wall, 45 at the wall's top, the zenith; GWToolbox++),
/// each row averaged over the azimuth and premultiplied by its alpha, with
/// the cloud layer's average over it as the dome draws them (`sky.frag`:
/// `ramp·a·(1 − cloud.a) + cloud·cloud.a`). `None` when the sky has no ramp.
fn sky_rows(
    sky: &eden_client::map_content::sky::MapSky,
    source: eden_client::map_content::sky::SkySource,
) -> Option<[[f32; 3]; 3]> {
    let layers = sky.sky_layers(source)?;
    let ramp = layers.ramp?;
    let rows = ramp_rows(ramp.width, ramp.height, &ramp.rgba)?;
    let Some(cloud) = layers.cloud.and_then(|c| premultiplied_mean(&c.rgba)) else {
        return Some(rows);
    };
    let [cr, cg, cb, ca] = cloud;
    Some(rows.map(|[r, g, b]| {
        [
            r.mul_add(1.0 - ca, cr),
            g.mul_add(1.0 - ca, cg),
            b.mul_add(1.0 - ca, cb),
        ]
    }))
}

/// The mean of RGBA8 texels premultiplied by alpha, and the mean alpha;
/// `None` for no texel.
fn premultiplied_mean(rgba: &[u8]) -> Option<[f32; 4]> {
    let texels = rgba.as_chunks::<4>().0;
    let count = texels.len();
    if count == 0 {
        return None;
    }
    let mut sum = [0.0_f64; 4];
    for &[r, g, b, alpha] in texels {
        let a = f64::from(alpha) / 255.0;
        for (s, c) in sum.iter_mut().zip([r, g, b]) {
            *s += f64::from(c) / 255.0 * a;
        }
        sum[3] += a;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "means in [0, 1]"
    )]
    Some(sum.map(|s| (s / count as f64) as f32))
}

/// [`sky_rows`]' rows of one RGBA8 ramp; `None` for an empty or short one.
fn ramp_rows(width: u32, height: u32, rgba: &[u8]) -> Option<[[f32; 3]; 3]> {
    let (w, h) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
    if w == 0 || h == 0 || rgba.len() < w.saturating_mul(h).saturating_mul(4) {
        return None;
    }
    let row_bytes = w.saturating_mul(4);
    let last = h.saturating_sub(1);
    let row = |v: f32| {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "v in [0, 1] times a texture side"
        )]
        let y = ((v * last as f32).round() as usize).min(last);
        let at = y.saturating_mul(row_bytes);
        let line = rgba
            .get(at..at.saturating_add(row_bytes))
            .unwrap_or_default();
        let mut sum = [0.0_f32; 3];
        for px in line.as_chunks::<4>().0 {
            let a = f32::from(px[3]) / 255.0;
            for (s, &c) in sum.iter_mut().zip(px) {
                *s += f32::from(c) / 255.0 * a;
            }
        }
        #[allow(clippy::cast_precision_loss, reason = "a texture side")]
        sum.map(|s| s / w as f32)
    };
    Some([row(0.5), row(0.25), row(0.0)])
}

/// `map`'s `AreaInfo` columns `ClimateForMap` reads, from the tables the
/// Completion window's area rule reads (`world_ui::completion::area_rows`)
/// plus the world-map icon; `None` when the exe has no row for it.
pub fn map_area(missions: &MissionNames, tables: &MapTables, map: u32) -> Option<MapArea> {
    let m16 = u16::try_from(map).ok()?;
    let (kind, flags) = missions.kind_flags(m16)?;
    let m = usize::from(m16);
    let [x, y] = tables.zones.get(m).map_or([0, 0], |zone| zone.icon);
    Some(MapArea {
        region: missions.region(m16).unwrap_or_default(),
        kind,
        flags,
        thumbnail: tables.thumbnails.get(m).copied().unwrap_or_default(),
        name_id: missions.name_id(m16).unwrap_or_default(),
        x,
        y,
    })
}

#[cfg(test)]
mod tests;
