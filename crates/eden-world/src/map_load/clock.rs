//! The clock a loaded map moves on: the water's time and bob, the props'
//! poses, and the zone haze and light last handed to the passes.

/// The clock the water surface moves on.
///
/// The client runs one global simulation for this: four phase accumulators
/// advanced every frame by `dt`, summed into a scalar that moves the **whole**
/// plane. Eden has no such loop, so the viewer keeps the one the surface needs
/// and nothing more — a start instant for the two scrolling layers' `time`,
/// and the client's own [`WaterBob`](eden_render::water::disc::WaterBob) for
/// the height.
///
/// **Held on the view rather than passed in** because it is state: a `dt` read
/// twice in one frame advances the bob twice, and a bob that jumps is a sea
/// that shudders.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent switches")]
pub struct MapClock {
    start: std::time::Instant,
    last: std::time::Instant,
    bob: eden_render::water::disc::WaterBob,
    /// Technique 1's noise animation ([`MapClock::water_noise`]) and the
    /// last [`MapClock::water`] step it advances by.
    noise: (eden_client::map_content::water::NoisePhase, f32),
    /// The moving and billboard props' poses (`prop_clock`).
    pub props: crate::prop_clock::PropClock,
    /// A shot's water time (`EDEN_ANIM_T`): held, so two shots of one camera
    /// draw the same water however long each load took.
    pub water_hold: Option<f32>,
    /// The zone-blended haze last handed to the passes
    /// (`map_view::upload::aim_map`), `None` before the first frame.
    pub haze: Option<([f32; 3], [f32; 4])>,
    /// The zone-blended water last handed to the water pass: the winner's
    /// record (its textures) and the two colours' bits.
    water: Option<(usize, [u32; 8])>,
    /// The zone-blended map light last handed to the passes, `None` before
    /// the first frame.
    pub light: Option<eden_client::map_content::sky::MapTerrainLight>,
    /// The horizon cull swept for this camera (`map_view::vis`), keyed by
    /// the map file id it was copied from.
    pub vis: Option<(u32, eden_client::map_content::vis::MapVis)>,
    /// The last frame's eye was under its terrain cell, so the scene holds no
    /// planes and the next one must be handed over even if unmoved.
    pub vis_buried: bool,
    /// The sky's cloud scrolls and the instant they last stepped
    /// ([`MapClock::sky_scroll`]).
    sky: (eden_client::map_content::sky::SkyScroll, std::time::Instant),
    /// The sky selection and sun last applied (`sky_select`).
    pub sky_select: crate::sky_select::Applied,
    /// The occluder fades run (`agent_view::animate`). Off in the map
    /// explorer and, in every standalone viewer
    /// and its shots: the client fades a prop between the camera and the
    /// player, and a free orbit focus is no player. Switched at run time by
    /// the list's "prop fade" row; off, no prop occludes and a faded one
    /// steps back to opaque.
    pub occluder_fade: bool,
    /// A cinematic plays this frame (`MapView::frame`): no prop occludes,
    /// applied with `occluder_fade` in `agent_view::animate`.
    pub cinematic: bool,
    /// The post override the player's death drives.
    pub death: crate::death_tint::DeathTint,
    /// The explorer's hovered prop
    /// ([`crate::prop_hover::PropHover::set`]).
    pub prop_hover: crate::prop_hover::PropHover,
    /// The props whose map lamps are off
    /// ([`crate::prop_lamps::PropLamps::set`]).
    pub prop_lamps: crate::prop_lamps::PropLamps,
    /// The Dev panel's "Freeze world" ([`MapClock::set_frozen`]): the instant
    /// the world's clocks stopped.
    frozen: Option<std::time::Instant>,
    /// The weather, on the world's clock
    /// ([`MapClock::weather_tick`]).
    pub weather: crate::map_weather::MapWeather,
    /// Day and Night; it stands still for [`MapClock::pause`].
    pub day: crate::day_clock::DayClock,
    /// The fires that light its night (`crate::day_lights`).
    pub lights: crate::day_lights::DayLights,
    /// The game flag `0x800` gate on the reflected agents
    /// (`eden_maps::maps_hud::MapsHud::reflect_agents`); `None` offline.
    pub reflect_agents: Option<bool>,
    /// The texture pack swap's state for this view (`mod_swap`).
    pub mod_swap: crate::mod_swap::ModSwap,
    /// `/cam fog off`: the map's fog not drawn ([`MapClock::set_fog_shown`]).
    fog_hidden: bool,
    /// [`Self::fog_hidden`] changed since the passes last took it.
    fog_moved: bool,
}

impl MapClock {
    pub fn new() -> Self {
        let now = std::time::Instant::now();
        Self {
            start: now,
            last: now,
            bob: eden_render::water::disc::WaterBob::new(),
            noise: (eden_client::map_content::water::NoisePhase::default(), 0.0),
            props: crate::prop_clock::PropClock::default(),
            water_hold: None,
            haze: None,
            water: None,
            light: None,
            vis: None,
            vis_buried: false,
            sky: (eden_client::map_content::sky::SkyScroll::default(), now),
            sky_select: crate::sky_select::Applied::default(),
            occluder_fade: true,
            cinematic: false,
            death: crate::death_tint::DeathTint::default(),
            prop_hover: crate::prop_hover::PropHover::default(),
            prop_lamps: crate::prop_lamps::PropLamps::default(),
            frozen: None,
            weather: crate::map_weather::MapWeather::default(),
            day: crate::day_clock::DayClock::default(),
            lights: crate::day_lights::DayLights::default(),
            reflect_agents: None,
            mod_swap: crate::mod_swap::ModSwap::default(),
            fog_hidden: false,
            fog_moved: false,
        }
    }

    /// `/cam fog on|off`: the map's distance fog drawn or not, for the
    /// terrain, the props and the water alike (the client switches its fog
    /// render state off for every draw). Kept across map loads.
    pub const fn set_fog_shown(&mut self, shown: bool) {
        if self.fog_hidden == shown {
            self.fog_hidden = !shown;
            self.fog_moved = true;
        }
    }

    /// Whether the map's fog is drawn.
    pub const fn fog_shown(&self) -> bool {
        !self.fog_hidden
    }

    /// Whether [`Self::set_fog_shown`] changed it since the last call.
    pub const fn take_fog_moved(&mut self) -> bool {
        std::mem::replace(&mut self.fog_moved, false)
    }

    /// The offline viewer's "Freeze world": every clock here stops where it
    /// is (the water, the sky, the props'); off, each goes on from there
    /// with no jump.
    pub fn set_frozen(&mut self, on: bool) {
        let now = std::time::Instant::now();
        match (on, self.frozen) {
            (true, None) => self.frozen = Some(now),
            (false, Some(at)) => {
                let pause = now.duration_since(at);
                self.start = self.start.checked_add(pause).unwrap_or(self.start);
                self.last = now;
                self.sky.1 = now;
                self.frozen = None;
            }
            _ => {}
        }
        self.props.set_frozen(on);
    }

    /// Whether [`MapClock::set_frozen`] holds the clocks.
    pub const fn frozen(&self) -> bool {
        self.frozen.is_some()
    }

    /// How long the world has been frozen; zero while it runs.
    pub fn pause(&self) -> std::time::Duration {
        self.frozen.map_or_default(|at| at.elapsed())
    }

    /// The world's clock (it does not run while frozen).
    pub fn world_time(&self) -> std::time::Duration {
        self.frozen
            .unwrap_or_else(std::time::Instant::now)
            .duration_since(self.start)
    }

    /// Seconds on the world's clock ([`Self::world_time`]).
    pub fn world_seconds(&self) -> f32 {
        self.world_time().as_secs_f32()
    }

    /// The sky's scrolls this frame at `rates` (shell layers, sheet)
    /// along the unit wind `wind_dir`; a shot's held time (`EDEN_ANIM_T`)
    /// gives the scrolls that many seconds in, so A/B shots match.
    pub fn sky_scroll(
        &mut self,
        rates: ([f32; 2], f32),
        wind_dir: [f32; 3],
    ) -> eden_client::map_content::sky::SkyScroll {
        if let Some(held) = self.water_hold {
            let mut scroll = eden_client::map_content::sky::SkyScroll::default();
            scroll.advance(held, rates, wind_dir);
            return scroll;
        }
        if self.frozen() {
            return self.sky.0;
        }
        let now = std::time::Instant::now();
        let dt = now.duration_since(self.sky.1).as_secs_f32();
        self.sky.1 = now;
        self.sky.0.advance(dt, rates, wind_dir);
        self.sky.0
    }

    /// Forgets the haze, the water and the light last applied, so the next
    /// [`MapClock::haze_moved`], [`MapClock::water_moved`] and
    /// [`MapClock::light_moved`] say they moved: a load has put the defaults'
    /// back in every pass.
    pub const fn forget_zones(&mut self) {
        self.haze = None;
        self.water = None;
        self.light = None;
        self.sky_select = crate::sky_select::Applied::NONE;
        // The defaults carry no overcast, and no hour.
        self.weather.forget();
        self.day.forget_light();
    }

    /// One weather tick on the world's clock -- no time
    /// passes while frozen or while a shot holds its time -- and whether the
    /// overcast moved since last handed to the passes
    /// ([`crate::map_weather::MapWeather::tick`]).
    pub fn weather_tick(&mut self) -> bool {
        let running = self.water_hold.is_none() && !self.frozen();
        self.weather.tick(std::time::Instant::now(), running)
    }

    /// Whether `light` differs from the light last applied (a colour byte, or
    /// an intensity by more than [`HAZE_EPSILON`] relative), recording it as
    /// applied when it does.
    pub fn light_moved(&mut self, light: eden_client::map_content::sky::MapTerrainLight) -> bool {
        let moved = self.light.is_none_or(|held| {
            let near = |a: f32, b: f32| (a - b).abs() <= HAZE_EPSILON * a.abs().max(1.0);
            held.sun_bgr != light.sun_bgr
                || held.ambient_bgr != light.ambient_bgr
                || !near(held.sun_intensity, light.sun_intensity)
                || !near(held.ambient_intensity, light.ambient_intensity)
        });
        if moved {
            self.light = Some(light);
        }
        moved
    }

    /// The zone-blended haze colour last applied, if any, at this hour.
    pub fn zone_haze(&self) -> Option<[f32; 3]> {
        self.haze.map(|(colour, _)| self.day.haze(colour))
    }

    /// Whether the zone water's winner record or colours differ from those
    /// last applied, recording them when they do: `(record moved, colours
    /// moved)`.
    pub fn water_moved(&mut self, record: usize, colours: [[f32; 4]; 2]) -> (bool, bool) {
        let mut bits = [0_u32; 8];
        for (slot, value) in bits.iter_mut().zip(colours.iter().flatten()) {
            *slot = value.to_bits();
        }
        let moved = match self.water {
            None => (true, true),
            Some((held, held_bits)) => (held != record, held_bits != bits),
        };
        self.water = Some((record, bits));
        moved
    }

    /// Whether `haze` differs from the haze last applied by more than
    /// [`HAZE_EPSILON`] of its own size in any operand (the colour is bytes
    /// over 255, so a change of one byte is far past it; a fog slope is one
    /// over a distance, far under 1), and records it as applied when it does.
    pub fn haze_moved(&mut self, haze: ([f32; 3], [f32; 4])) -> bool {
        let moved = self.haze.is_none_or(|(colour, params)| {
            colour
                .iter()
                .chain(&params)
                .zip(haze.0.iter().chain(&haze.1))
                .any(|(a, b)| (a - b).abs() > HAZE_EPSILON * a.abs().max(b.abs()))
        });
        if moved {
            self.haze = Some(haze);
        }
        moved
    }

    /// Advances the bob and returns `(seconds since the viewer opened, the
    /// surface's world z)` -- or the held time and the unadvanced bob.
    pub fn water(&mut self, base_height: f32, bob_amplitude: f32) -> (f32, f32) {
        self.noise.1 = 0.0;
        if let Some(held) = self.water_hold {
            return (held, self.bob.sea_level(base_height, bob_amplitude));
        }
        if self.frozen() {
            return (
                self.world_seconds(),
                self.bob.sea_level(base_height, bob_amplitude),
            );
        }
        let now = std::time::Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32();
        self.last = now;
        self.bob.advance(dt);
        self.noise.1 = dt;
        (
            now.duration_since(self.start).as_secs_f32(),
            self.bob.sea_level(base_height, bob_amplitude),
        )
    }

    /// Technique 1's noise frame this frame, advanced by the last
    /// [`MapClock::water`] step (none while held or frozen); `None` for any
    /// other technique, which keeps the perturb layer.
    pub fn water_noise(&mut self, water: &eden_client::map_content::water::MapWater) -> Option<u8> {
        let (noise, dt) = &mut self.noise;
        noise.step(*dt, water)
    }
}

/// The relative change in a fog operand below which the zone blend's haze is
/// not handed to the passes again: about one world unit of a fog distance,
/// so a walking camera rewrites the water's shading a few times a second
/// rather than every frame.
const HAZE_EPSILON: f32 = 1e-4;

#[cfg(test)]
mod tests {
    /// The zone haze is handed over on the first frame, not again while it
    /// holds still, by a byte of colour, and again after a map load
    /// (`forget_haze`) even unmoved. **Fails if** a load leaves the clock
    /// believing the passes still hold the blend (the window's clock outlives
    /// the load that reset them).
    #[test]
    fn the_zone_haze_is_reapplied_after_a_load() {
        let mut clock = super::MapClock::new();
        let haze = ([0.25, 0.5, 0.75], [-1e-4, 1.5, 0.0, 0.0]);
        assert!(clock.haze_moved(haze), "first frame");
        assert!(!clock.haze_moved(haze), "unmoved");
        let byte = ([0.25 + 1.0 / 255.0, 0.5, 0.75], haze.1);
        assert!(clock.haze_moved(byte), "one colour byte");
        clock.forget_zones();
        assert!(clock.haze_moved(byte), "after a load");
    }

    /// A fog whose far end alone moves is handed over: its slopes are far
    /// under 1. **Fails if** a step is measured against 1 and not against the
    /// operand.
    #[test]
    fn a_moved_fog_distance_is_a_moved_haze() {
        let mut clock = super::MapClock::new();
        let fog = |span: f32| ([0.25, 0.5, 0.75], [-1.0 / span, 1.0, 0.0, 0.0]);
        assert!(clock.haze_moved(fog(20_000.0)), "first frame");
        assert!(clock.haze_moved(fog(10_000.0)), "half the distance");
        assert!(!clock.haze_moved(fog(10_000.5)), "half a unit");
    }

    /// The zone light likewise: handed over on the first frame, not again
    /// while it holds still, on a colour byte or an intensity step, and again
    /// after a load. **Fails if** a moving camera's blend never reaches the
    /// passes, or a load leaves the anchor light standing.
    #[test]
    fn the_zone_light_is_reapplied_when_it_moves_and_after_a_load() {
        let mut clock = super::MapClock::new();
        let light = eden_client::map_content::sky::MapTerrainLight {
            sun_bgr: [40, 80, 160],
            sun_intensity: 0.75,
            ambient_bgr: [200, 100, 120],
            ambient_intensity: 0.5,
            sun_direction: [0.0, 0.0, 1.0],
        };
        assert!(clock.light_moved(light), "first frame");
        assert!(!clock.light_moved(light), "unmoved");
        let byte = eden_client::map_content::sky::MapTerrainLight {
            ambient_bgr: [201, 100, 120],
            ..light
        };
        assert!(clock.light_moved(byte), "one ambient byte");
        let dimmer = eden_client::map_content::sky::MapTerrainLight {
            sun_intensity: 0.7,
            ..byte
        };
        assert!(clock.light_moved(dimmer), "a sun intensity step");
        clock.forget_zones();
        assert!(clock.light_moved(dimmer), "after a load");
    }

    /// `/cam fog`: shown at first; a change is handed to the passes once, a
    /// repeat of the same state is not a change, and a load keeps it.
    /// **Fails if** the fog switch never re-applies the environment, or
    /// re-applies every frame.
    #[test]
    fn the_fog_switch_is_handed_over_once_per_change() {
        let mut clock = super::MapClock::new();
        assert!(clock.fog_shown());
        assert!(!clock.take_fog_moved());
        clock.set_fog_shown(false);
        assert!(!clock.fog_shown());
        assert!(clock.take_fog_moved(), "changed");
        assert!(!clock.take_fog_moved(), "taken");
        clock.set_fog_shown(false);
        assert!(!clock.take_fog_moved(), "the same state");
        clock.forget_zones();
        assert!(!clock.fog_shown(), "kept across a load");
        clock.set_fog_shown(true);
        assert!(clock.take_fog_moved());
    }
}
