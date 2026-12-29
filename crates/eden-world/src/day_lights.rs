//! The lights of fires in the map view: what burns on the map and on the
//! characters is shown to [`Lights`] once a frame, and the lights it makes of
//! them are kept here.
//!
//! [`DayLights`] lives on `MapClock`. `agent_view::animate` calls [`begin`],
//! has everything that is drawn shown to [`Shown`], then calls
//! [`DayLights::finish`]; `aim_map` hands [`of_frame`] to the passes.
//! With no day, or its fire lights switched off, there is no [`Shown`], so
//! nothing is looked at and nothing is lit.
//!
//! Source: GWToolbox++ `Windows/GwForever/MapModels.cpp` (MIT):
//! `CurrentFlame`, which draws are flames and whose they are.

use std::time::Duration;

use eden_client::SceneTexture;
use eden_client::agent_model::AgentModel;
use eden_client::agent_model::clouds::{CloudDraw, Sprite};
use eden_client::day_night::lights::{
    Burner, DrawKind, EffectPart, Emission, FlameDraw, FlameSource, Glow, KnownLight,
    LightSettings, Lights, PointLight, Sparks, View, sun_highlight,
};
use eden_client::day_night::state::DayState;
use eden_client::part_stages::{PartArg, PartArgRef, PartChannel, PartStage, PartStages};
use eden_render::point_lights::{self, Highlights, PointLights};

use crate::map_load::clock::MapClock;

/// A fire of the map is a light once it was seen for a second, and comes on by
/// and by: a held picture is looked at this often, [`LOOK_STEP`] apart.
const HELD_LOOKS: u32 = 13;
/// See [`HELD_LOOKS`].
const LOOK_STEP: Duration = Duration::from_millis(100);

/// A particle cloud that gives light.
#[derive(Clone, Copy, Debug)]
pub struct CloudFlame {
    /// With the triangles of one particle.
    pub draw: FlameDraw,
    /// Its particles' colour tints the texture ([`tints`]); their alpha fades
    /// it always. A map that halves both (`CloudLook::halves_colour`) doubles
    /// them again as it draws, so that is left out.
    tinted: bool,
}

impl CloudFlame {
    /// How much its particle `sprite`, not halved, glows
    /// ([`FlameDraw::particle_glow`]).
    pub fn glow(&self, sprite: &Sprite) -> f32 {
        let (tint, alpha) = self.tint(sprite);
        self.draw.particle_glow(sprite.size, tint, alpha)
    }

    /// Adds the particles of `cloud`, drawn so, to `sparks`.
    pub fn add_to(&self, sparks: &mut Sparks, cloud: &CloudDraw) {
        for sprite in &cloud.sprites {
            let at = (sprite.centre, sprite.size);
            sparks.see(&self.draw, at, self.tint(sprite));
        }
    }

    /// What tints the texture of `sprite`, and what fades it.
    const fn tint(&self, sprite: &Sprite) -> ([u8; 3], u8) {
        let [r, g, b, alpha] = sprite.colour;
        let tint = if self.tinted { [r, g, b] } else { [u8::MAX; 3] };
        (tint, alpha)
    }
}

/// A particle cloud that is a fire on a character.
#[derive(Clone, Copy, Debug)]
pub struct CarriedFlame {
    flame: CloudFlame,
    /// `ModelCloud::size_at_rest`.
    at_rest: f32,
}

impl CarriedFlame {
    /// Each particle cloud of `model` ([`flames_of`]). `mod2x`: the map's.
    pub fn all_of(model: &AgentModel, mod2x: bool) -> Vec<Option<Self>> {
        let clouds = model.clouds().iter().zip(flames_of(model, mod2x));
        clouds
            .map(|(cloud, flame)| {
                Some(Self {
                    flame: flame.filter(|flame| flame.draw.is_fire())?,
                    at_rest: cloud.size_at_rest(),
                })
            })
            .collect()
    }

    /// Where the fire `key` burns, drawn as `cloud`; `None`: it has no
    /// particle. One that leaves its particles behind is where it is now, not
    /// where they are, and as large as when it stands still.
    /// `gadget`: one holds it, nobody carries it.
    pub fn source(&self, cloud: &CloudDraw, key: u64, gadget: bool) -> Option<FlameSource> {
        let of_all = || bounds(cloud.sprites.iter().map(|s| s.centre), cloud.reach);
        let (low, high) = match cloud.emitters {
            None => of_all()?,
            Some(_) if cloud.sprites.is_empty() => return None,
            Some((low, high)) => {
                // Half the diagonal of a cube is its half side times this.
                let side = self.at_rest / 3.0_f32.sqrt();
                (low.map(|v| v - side), high.map(|v| v + side))
            }
        };
        let glow = cloud.sprites.iter().map(|s| self.flame.glow(s)).sum();
        let source = if gadget {
            FlameSource::held
        } else {
            FlameSource::carried
        };
        Some(source(low, high, key, glow))
    }
}

/// Whether `stage`, the first, takes the vertex colour into its own, as those
/// of sparks do not: theirs is black.
fn tints(stage: &PartStage) -> bool {
    /// `D3DTOP_SELECTARG1`, `D3DTOP_SELECTARG2`.
    const FIRST: u32 = 2;
    const SECOND: u32 = 3;
    let PartChannel { d3d_op, arg1, arg2 } = stage.colour;
    // Before the first stage the current colour is the vertex's.
    let reads = |arg: PartArgRef| matches!(arg.source, PartArg::Diffuse | PartArg::Current);
    (d3d_op != SECOND && reads(arg1)) || (d3d_op != FIRST && reads(arg2))
}

/// The box around `centres` and `reach` around each; `None` without one.
fn bounds(centres: impl Iterator<Item = [f32; 3]>, reach: f32) -> Option<([f32; 3], [f32; 3])> {
    let mut out: Option<([f32; 3], [f32; 3])> = None;
    for centre in centres {
        let (low, high) = out.get_or_insert((centre, centre));
        for ((low, high), at) in low.iter_mut().zip(high).zip(centre) {
            *low = low.min(at);
            *high = high.max(at);
        }
    }
    let (low, high) = out?;
    Some((low.map(|v| v - reach), high.map(|v| v + reach)))
}

/// The fires that are known, and the lights they are now.
#[derive(Debug, Default)]
pub struct DayLights {
    /// The options' settings; a shot has the defaults.
    settings: LightSettings,
    lights: Lights,
    /// What burns this frame; `None`: nothing gives light.
    shown: Option<Shown>,
    /// The last frame's lights, the most important first.
    found: Vec<PointLight>,
    /// How far it was night in it, and the highlight of the sun or the moon;
    /// `None`: nothing gave light.
    sky: Option<(f32, [f32; 3])>,
}

/// What burns in one frame.
#[derive(Debug)]
pub struct Shown {
    day: DayState,
    view: View,
    now: Duration,
    /// How often the frame is looked at.
    looks: u32,
    flames: Vec<(FlameDraw, FlameSource)>,
    /// The meshes that would burn but are hidden.
    hidden: Vec<(FlameDraw, FlameSource)>,
    /// The parts that glow.
    glows: Vec<Glow>,
    /// The parts of effects.
    effects: Vec<EffectPart>,
    /// The sparks of effects, by effect.
    sparks: Vec<(u64, Sparks)>,
}

/// A new frame seen from `eye` to `focus`, `fov_y` radians high and `aspect`
/// times as wide.
pub fn begin(
    clock: &mut MapClock,
    (eye, focus): ([f32; 3], [f32; 3]),
    (aspect, fov_y): (f32, f32),
) {
    let paused = clock.pause();
    let (now, looks) = match clock.water_hold {
        Some(held) => (
            Duration::try_from_secs_f32(held).unwrap_or_default(),
            HELD_LOOKS,
        ),
        None => (clock.world_time(), 1),
    };
    let day = if clock.lights.settings.enabled {
        clock.day.state(paused)
    } else {
        None
    };
    clock.lights.shown = day.and_then(|day| {
        Some(Shown {
            day,
            view: View::new(eye, focus, fov_y, aspect)?,
            now,
            looks,
            flames: Vec::new(),
            hidden: Vec::new(),
            glows: Vec::new(),
            effects: Vec::new(),
            sparks: Vec::new(),
        })
    });
}

/// Whether the frames of this map are drawn with the light of fires, or behind
/// a loading screen those of the next one: its load prepares for that, and the
/// passes keep it till then.
pub fn ahead(clock: &MapClock) -> bool {
    clock.lights.settings.enabled && clock.day.ahead()
}

/// [`DayLights::drawn`] in the light of the hour, for the passes. While no day
/// is there yet but one is [`ahead`], a list without lights: a pass that takes
/// it is not built anew when the day comes.
pub fn of_frame(clock: &MapClock, sun: f32) -> Option<PointLights> {
    match clock.lights.drawn(sun) {
        Some(lights) => Some(PointLights {
            hour: clock.day.left(),
            ..lights
        }),
        None => ahead(clock).then(PointLights::default),
    }
}

impl DayLights {
    /// The options' settings, each frame.
    pub const fn set(&mut self, settings: LightSettings) {
        self.settings = settings;
    }

    /// Where to show what burns; `None`: nothing gives light.
    pub const fn shown(&mut self) -> Option<&mut Shown> {
        self.shown.as_mut()
    }

    /// Everything was shown: the lights that matter most around `player`
    /// (`None`: around the eye).
    pub fn finish(&mut self, player: Option<[f32; 3]>) {
        let shown = self.shown.take();
        self.sky = shown
            .as_ref()
            .map(|shown| (shown.day.night, sun_highlight(&shown.day)));
        let found = shown.map_or_default(|shown| self.look(&shown, player));
        if found.len() != self.found.len() {
            tracing::debug!(
                fires = self.lights.fires(),
                lights = found.len(),
                "day lights: {}",
                places(&found)
            );
        }
        self.found = found;
    }

    /// The settings, how far it is night, and every light of the last frame,
    /// drawn or not, for a report; `None`: nothing gives light.
    pub fn known(&self) -> Option<(LightSettings, f32, Vec<KnownLight>)> {
        let (night, _) = self.sky?;
        Some((self.settings, night, self.lights.known()))
    }

    /// The lights of the frame that [`Self::finish`] has just closed, for the
    /// ground and the models; `None`: nothing gives light. `sun`: the share of
    /// it, or of the moon, that the weather leaves (`0..=1`). Without the hour
    /// ([`PointLights::hour`]), which the day's clock has.
    pub fn drawn(&self, sun: f32) -> Option<PointLights> {
        let (night, highlight) = self.sky?;
        let light = |light: &PointLight| point_lights::PointLight {
            position: light.position,
            radius: light.radius,
            colour: light.colour.map(|c| c * light.gain),
            wrap: light.wrap,
            share: light.share,
            size: light.size,
            narrow: light.narrow,
        };
        Some(PointLights {
            night,
            lights: self.found.iter().map(light).collect(),
            highlights: Highlights {
                strength: self.settings.highlights,
                sun: highlight.map(|c| c * sun),
            },
            hour: None,
            shadows: self.settings.shadows,
        })
    }

    /// The lights of `shown`.
    fn look(&mut self, shown: &Shown, player: Option<[f32; 3]>) -> Vec<PointLight> {
        for look in 0..shown.looks {
            let now = shown.now.saturating_add(LOOK_STEP.saturating_mul(look));
            self.lights
                .begin(&self.settings, &shown.day, Some(shown.view), now);
            for (draw, source) in &shown.hidden {
                self.lights.hide_flame(draw, source);
            }
            for (draw, source) in &shown.flames {
                self.lights.see_flame(draw, source);
            }
            for glow in &shown.glows {
                self.lights.see_glow(glow);
            }
            for (effect, sparks) in &shown.sparks {
                self.lights.see_sparks(*effect, sparks);
            }
        }
        // A part of an effect is in at once: the last look is enough.
        for part in &shown.effects {
            self.lights.see_effect(*part);
        }
        self.lights.collect(player)
    }
}

impl Shown {
    /// The cloud `burner` of the map whose [`flames_of`] is `flame`: its particles are at
    /// `centres` and reach this far around them (`CloudSims::reach`).
    /// `scattered`: the map scatters it, and its particles glow so much in all
    /// ([`CloudFlame::glow`]). Its rain and splashes glow as well, but only
    /// fire is a light there.
    pub fn see(
        &mut self,
        (flame, burner): (&FlameDraw, Burner),
        (centres, reach): (impl Iterator<Item = [f32; 3]>, f32),
        scattered: Option<f32>,
    ) {
        if scattered.is_some() && !flame.is_fire() {
            return;
        }
        let mut count = 0_usize;
        let centres = centres.inspect(|_| count = count.saturating_add(1));
        let Some((low, high)) = bounds(centres, reach) else {
            return;
        };
        let draw = FlameDraw {
            triangles: flame.triangles.saturating_mul(count),
            ..*flame
        };
        let source = match scattered {
            None => Some(FlameSource::particles(low, high)),
            Some(glow) => FlameSource::scattered(low, high, glow),
        };
        self.flames
            .extend(source.map(|source| (draw, source.of(burner))));
    }

    /// The fire `key` on a character or a `gadget`, drawn as `cloud`.
    pub fn see_carried(
        &mut self,
        flame: &CarriedFlame,
        cloud: &CloudDraw,
        (key, gadget): (u64, bool),
    ) {
        if let Some(source) = flame.source(cloud, key, gadget) {
            let draw = flame.flame.draw;
            let triangles = draw.triangles.saturating_mul(cloud.sprites.len());
            let draw = FlameDraw { triangles, ..draw };
            self.flames.push((draw, source));
        }
    }

    /// Whether what burns at `source` can be near enough to be a light.
    pub fn reaches(&self, source: &FlameSource) -> bool {
        self.view.reaches(source)
    }

    /// A mesh of the map that is drawn, with its [`flame_of`].
    pub fn see_mesh(&mut self, draw: FlameDraw, source: FlameSource) {
        self.flames.push((draw, source));
    }

    /// A mesh of the map that is hidden now: not one that is only out of the
    /// picture.
    pub fn hide_mesh(&mut self, draw: FlameDraw, source: FlameSource) {
        self.hidden.push((draw, source));
    }

    /// Whether what glows at `position` is near enough to be a light.
    pub fn near(&self, position: [f32; 3]) -> bool {
        self.view.near(position)
    }

    /// A part that glows ([`Lights::see_glow`]).
    pub fn see_glow(&mut self, glow: Glow) {
        self.glows.push(glow);
    }

    /// A part of an effect ([`Lights::see_effect`]).
    pub fn see_effect(&mut self, part: EffectPart) {
        self.effects.push(part);
    }

    /// The sparks of an effect ([`Lights::see_sparks`]).
    pub fn see_sparks(&mut self, effect: u64, sparks: Sparks) {
        self.sparks.push((effect, sparks));
    }
}

/// Each particle cloud of `model` as the lights see it ([`flame_of`]).
/// `mod2x`: the map's.
pub fn flames_of(model: &AgentModel, mod2x: bool) -> Vec<Option<CloudFlame>> {
    clouds_of(model, mod2x, flame_of)
}

/// Each particle cloud of the effect `model` whose particles add to the
/// picture, whatever their colour. `mod2x`: the map's.
pub fn sparks_of(model: &AgentModel, mod2x: bool) -> Vec<Option<CloudFlame>> {
    clouds_of(model, mod2x, |of, kind, textures| {
        let sparks = kind.adds() && !kind.depth_write;
        sparks.then(|| drawn_as(of, kind, textures))?
    })
}

/// Each particle cloud of `model` as `seen` takes it, by its program, its kind
/// and the model's textures.
fn clouds_of(
    model: &AgentModel,
    mod2x: bool,
    seen: impl Fn((Option<&PartStages>, Option<u32>), DrawKind, &[SceneTexture]) -> Option<FlameDraw>,
) -> Vec<Option<CloudFlame>> {
    let flame = |cloud: &eden_client::agent_model::clouds::ModelCloud| {
        let look = &cloud.look;
        let program = look.stages.get(mod2x).ok()?;
        let kind = DrawKind::of(look.state, look.alpha_test.is_some());
        let draw = seen((Some(program), None), kind, model.textures())?;
        let triangles = if cloud.quads() { 2 } else { 1 };
        Some(CloudFlame {
            draw: FlameDraw { triangles, ..draw },
            tinted: program.stages.first().is_some_and(tints),
        })
    };
    model.clouds().iter().map(flame).collect()
}

/// What is drawn as `kind` by its first pass's `program`, or without one with
/// the texture `base`, as the lights see it. It has no triangles yet; `None`:
/// it never gives light.
pub fn flame_of(
    (program, base): (Option<&PartStages>, Option<u32>),
    kind: DrawKind,
    textures: &[SceneTexture],
) -> Option<FlameDraw> {
    // Most of a map is solid: its textures are not measured.
    if !kind.may_shine() {
        return None;
    }
    drawn_as((program, base), kind, textures).filter(FlameDraw::gives_light)
}

/// [`flame_of`], light or not; `None`: its texture cannot be measured.
fn drawn_as(
    (program, base): (Option<&PartStages>, Option<u32>),
    kind: DrawKind,
    textures: &[SceneTexture],
) -> Option<FlameDraw> {
    let emission = emission_of((program, base), textures)?;
    let halved = program.is_some_and(|program| program.tfactor_halved);
    let [_, _, _, factor_alpha] = eden_mapdraw::stage_map::tfactor(halved);
    Some(FlameDraw {
        kind,
        triangles: 0,
        sample: emission.sample(kind.uses_alpha()),
        factor_alpha,
    })
}

/// What the first texture of `program`, or without one the texture `base`,
/// gives off; `None`: there is none, or it cannot be measured.
pub fn emission_of(
    (program, base): (Option<&PartStages>, Option<u32>),
    textures: &[SceneTexture],
) -> Option<Emission> {
    let first = |program: &PartStages| {
        let slot = usize::from(program.stages.first()?.slot?);
        *program.textures.get(slot)?
    };
    let file = program.map_or(base, first)?;
    Emission::of(textures.iter().find(|t| t.file_id() == file)?)
}

/// `lights` as the log names them: place, reach, brightness and colour.
fn places(lights: &[PointLight]) -> String {
    let one = |light: &PointLight| {
        let ([x, y, z], [red, green, blue]) = (light.position, light.colour);
        format!(
            "({x:.0}, {y:.0}, {z:.0}) reach {:.0} gain {:.2} rgb {red:.2} {green:.2} {blue:.2}",
            light.radius, light.gain
        )
    };
    lights.iter().map(one).collect::<Vec<_>>().join("; ")
}

/// The lights of one frame at night in which `show` shows what glows, seen
/// from 300 over the ground at the map's middle along X.
#[cfg(test)]
pub fn lit_at_night(show: impl FnOnce(&mut Shown)) -> Vec<PointLight> {
    lit(MapClock::new(), show)
}

/// [`lit_at_night`] of a held picture without flicker, in which fires are all
/// the way in.
#[cfg(test)]
pub fn lit_while_held(show: impl FnOnce(&mut Shown)) -> Vec<PointLight> {
    let mut clock = MapClock::new();
    clock.water_hold = Some(1.0);
    clock.lights.set(LightSettings {
        flicker: false,
        ..LightSettings::default()
    });
    lit(clock, show)
}

#[cfg(test)]
fn lit(mut clock: MapClock, show: impl FnOnce(&mut Shown)) -> Vec<PointLight> {
    clock.day = crate::day_clock::parse_shot("23:638").expect("a day");
    begin(
        &mut clock,
        ([0.0, 0.0, -300.0], [900.0, 0.0, -100.0]),
        (1.6, 1.0),
    );
    show(clock.lights.shown().expect("a night"));
    clock.lights.finish(None);
    clock.lights.found
}

#[cfg(test)]
mod carried_survey;
#[cfg(test)]
pub(crate) use carried_survey::carried_fires;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day_clock::parse_shot;
    use eden_assets::material::BlendFactor;
    use eden_client::agent_model::clouds::SpriteShape;
    use eden_client::day_night::lights::TextureSample;
    use eden_client::part_stages::{PartTexCoord, StageAddress};

    const EYE: [f32; 3] = [0.0, 0.0, -300.0];
    const AHEAD: [f32; 3] = [900.0, 0.0, -100.0];
    /// What a fire of these tests is.
    const FIRE: Burner = Burner::Cloud(0, 0);

    /// A map view at 23:00 with nothing on it.
    fn night() -> MapClock {
        let mut clock = MapClock::new();
        clock.day = parse_shot("23:638").expect("a day");
        clock
    }

    /// A cloud of quads.
    fn flame() -> FlameDraw {
        FlameDraw {
            kind: DrawKind {
                blend: Some((BlendFactor::SrcAlpha, BlendFactor::One)),
                depth_write: false,
                alpha_test: false,
                bones: false,
            },
            triangles: 2,
            sample: TextureSample {
                mean: [0.5, 0.3, 0.1],
                bright: [1.0, 0.55, 0.15],
                bright_weight: 16.0,
                lit_strength: 0.6,
            },
            factor_alpha: 255,
        }
    }

    /// One frame of `clock` in which `show` shows what burns; its lights.
    fn frame_of(clock: &mut MapClock, show: impl FnOnce(&mut Shown)) -> Vec<PointLight> {
        begin(clock, (EYE, AHEAD), (1.6, 1.0));
        if let Some(shown) = clock.lights.shown() {
            show(shown);
        }
        clock.lights.finish(None);
        clock.lights.found.clone()
    }

    /// One frame of `clock` in which a flame burns at `x`; its lights.
    fn frame(clock: &mut MapClock, x: f32, scattered: Option<f32>) -> Vec<PointLight> {
        frame_of(clock, |shown| {
            let centres = std::iter::once([x, 0.0, -50.0]);
            shown.see((&flame(), FIRE), (centres, 20.0), scattered);
        })
    }

    /// The one light of the fire that `cloud` draws, without its flicker.
    fn steady(cloud: &CloudDraw) -> PointLight {
        let mut clock = night();
        clock.water_hold = Some(1.0);
        clock.lights.set(LightSettings {
            flicker: false,
            ..LightSettings::default()
        });
        let found = frame_of(&mut clock, |shown| {
            shown.see_carried(&torch(), cloud, (7, false));
        });
        let [light] = found.as_slice() else {
            panic!("{found:?}");
        };
        *light
    }

    /// The fire of a hand's torch, 30 large at rest.
    fn torch() -> CarriedFlame {
        CarriedFlame {
            flame: CloudFlame {
                draw: flame(),
                tinted: true,
            },
            at_rest: 30.0,
        }
    }

    /// Ten particles with the alpha `alpha`, from `x` on and `apart` apart,
    /// that together are as bright as a torch (a glow of 180) when they are
    /// opaque.
    fn particles(x: f32, apart: f32, alpha: u8) -> CloudDraw {
        let at = |i: u8| Sprite {
            centre: [x - apart * f32::from(i), 0.0, -50.0],
            size: 6.0,
            colour: [255, 255, 255, alpha],
            uvs: [[0.0; 2]; 4],
            shape: SpriteShape::Billboard,
        };
        CloudDraw {
            cloud: 0,
            reach: 15.0,
            emitters: None,
            sprites: (0..10).map(at).collect(),
        }
    }

    /// A held picture shows the map's fires and the carried ones, all the way
    /// in and always as bright; a running one has none in the first frame.
    ///
    /// Fails when a held picture is looked at once, or 12 times.
    #[test]
    fn a_held_picture_has_its_fires() {
        let carried = |clock: &mut MapClock| {
            frame_of(clock, |shown| {
                shown.see_carried(&torch(), &particles(500.0, 1.0, 255), (7, false));
            })
        };
        let mut clock = night();
        assert!(frame(&mut clock, 500.0, None).is_empty(), "just seen");
        assert!(carried(&mut night()).is_empty(), "just lit");

        clock = night();
        clock.water_hold = Some(1.0);
        assert_eq!(carried(&mut clock).len(), 1, "carried");

        clock = night();
        clock.water_hold = Some(1.0);
        let first = frame(&mut clock, 500.0, None);
        assert_eq!(first.len(), 1);
        assert!(first[0].share > 0.999, "{first:?}");
        assert_eq!(first, frame(&mut clock, 500.0, None), "the next frame");
    }

    /// Fails when `begin` ignores the switch.
    #[test]
    fn nothing_is_looked_at_without_a_day_or_its_lights() {
        let mut clock = MapClock::new();
        clock.water_hold = Some(1.0);
        begin(&mut clock, (EYE, AHEAD), (1.6, 1.0));
        assert!(clock.lights.shown().is_none(), "no day");

        let mut clock = night();
        clock.water_hold = Some(1.0);
        assert_eq!(frame(&mut clock, 500.0, None).len(), 1);
        clock.lights.set(LightSettings {
            enabled: false,
            ..LightSettings::default()
        });
        begin(&mut clock, (EYE, AHEAD), (1.6, 1.0));
        assert!(clock.lights.shown().is_none(), "switched off");
        clock.lights.finish(None);
        assert!(clock.lights.found.is_empty(), "the last lights are gone");
    }

    /// The passes get the last frame's lights, their brightness in their
    /// colour. A night without a fire is still a list, so nothing is rebuilt
    /// when one comes into view; without a night there is none.
    ///
    /// Fails when `drawn` leaves the gain out, or `finish` keeps the last
    /// frame's night.
    #[test]
    fn the_passes_get_the_frames_lights() {
        let mut clock = night();
        clock.water_hold = Some(1.0);
        assert_eq!(clock.lights.drawn(1.0), None, "before the first frame");
        begin(&mut clock, (EYE, AHEAD), (1.6, 1.0));
        clock.lights.finish(None);
        let dark = clock.lights.drawn(1.0).expect("a night");
        assert!(dark.lights.is_empty() && dark.night > 0.9, "{dark:?}");
        // The moon's highlight, as far as the weather leaves it.
        let [clear, half] = [1.0, 0.5].map(|sun| {
            let drawn = clock.lights.drawn(sun).expect("a night").highlights;
            assert!((drawn.strength - 1.0).abs() < 1e-6, "{drawn:?}");
            drawn.sun
        });
        assert!(clear[2] > 0.1 && clear[2] > clear[0], "{clear:?}");
        assert!((clear[2] - 2.0 * half[2]).abs() < 1e-6, "{half:?}");

        let found = frame(&mut clock, 500.0, None);
        let [light] = found.as_slice() else {
            panic!("{found:?}");
        };
        let drawn = clock.lights.drawn(1.0).expect("a night").lights;
        let expected = point_lights::PointLight {
            position: light.position,
            radius: light.radius,
            colour: light.colour.map(|c| c * light.gain),
            wrap: light.wrap,
            share: light.share,
            size: light.size,
            narrow: false,
        };
        assert!(light.gain > 1.5 && light.size > 1.0, "{light:?}");
        assert_eq!(drawn, [expected]);

        clock.day = crate::day_clock::DayClock::default();
        begin(&mut clock, (EYE, AHEAD), (1.6, 1.0));
        clock.lights.finish(None);
        assert_eq!(clock.lights.drawn(1.0), None, "no day");
    }

    /// **A load knows whether its map will be lit by fires**, and what the
    /// passes hold from there to the first frame with a day changes nothing: a
    /// list without lights, on a map or behind a loading screen, and none with
    /// the effects or the fires switched off or with no map to come.
    ///
    /// Fails with `ahead` without the lights' switch, `DayClock::ahead` without
    /// the effects' or without the loading screen, or `of_frame` without
    /// `ahead`.
    #[test]
    fn a_load_knows_whether_fires_will_light_its_map() {
        for (effects, fires, map, loading, lit) in [
            (true, true, 638, false, true),
            (true, true, 0, true, true),
            (true, true, 0, false, false),
            (false, true, 638, false, false),
            (false, true, 0, true, false),
            (true, false, 638, false, false),
            (true, false, 0, true, false),
        ] {
            let mut clock = MapClock::new();
            let inputs = eden_mapdraw::day_inputs::DayInputs {
                settings: eden_client::day_night::settings::DaySettings::default(),
                set: false,
                on: effects,
                map,
            };
            clock.day.set(inputs, Duration::ZERO);
            clock.day.shadows.set(clock.day.shadows.settings, loading);
            clock.lights.set(LightSettings {
                enabled: fires,
                ..LightSettings::default()
            });
            let what = format!("effects {effects}, fires {fires}, map {map}, loading {loading}");
            assert_eq!(ahead(&clock), lit, "{what}");
            let empty = lit.then(PointLights::default);
            assert_eq!(of_frame(&clock, 1.0), empty, "{what}");
        }
        // A frame's own list goes before it.
        let mut clock = night();
        clock.water_hold = Some(1.0);
        frame(&mut clock, 500.0, None);
        assert_eq!(of_frame(&clock, 1.0).map(|l| l.lights.len()), Some(1));
    }

    /// The box is the particles' and what they reach around them.
    ///
    /// Fails when the reach is left out.
    #[test]
    fn a_flame_is_as_large_as_its_cloud() {
        let mut clock = night();
        begin(&mut clock, (EYE, AHEAD), (1.6, 1.0));
        let shown = clock.lights.shown().expect("a night");
        shown.see((&flame(), FIRE), (std::iter::empty(), 30.0), None);
        let centres = [[100.0, 0.0, 0.0], [200.0, 0.0, 0.0]];
        shown.see((&flame(), FIRE), (centres.into_iter(), 30.0), None);
        let [(draw, source)] = shown.flames.as_slice() else {
            panic!("{:?}", shown.flames);
        };
        assert_eq!(draw.triangles, 4);
        let expected = FlameSource::particles([70.0, -30.0, -30.0], [230.0, 30.0, 30.0]);
        assert_eq!(*source, expected.of(FIRE));
    }

    /// **A CARRIED LIGHT STAYS WITH ITS FIRE**: one whose particles trail 270
    /// behind a runner is where the fire is, and as bright as at rest; one
    /// whose particles come along is in their middle.
    ///
    /// Fails when `emitters` is not looked at.
    #[test]
    fn a_runners_light_does_not_trail_behind() {
        let light = |apart: f32, left_behind: bool| {
            let mut cloud = particles(500.0, apart, 255);
            let fire = [500.0, 0.0, -50.0];
            cloud.emitters = left_behind.then_some((fire, fire));
            steady(&cloud)
        };
        let (rest, runs) = (light(0.0, true), light(30.0, true));
        assert_eq!(rest, runs);
        assert!((runs.position[0] - 500.0).abs() < 1.0, "{runs:?}");
        assert!((runs.radius - 240.0).abs() < 0.1, "{runs:?}");
        let along = light(2.0, false);
        assert!((along.position[0] - 491.0).abs() < 1.0, "{along:?}");
    }

    /// Sparks whose material leaves their black colour out glow by their
    /// texture.
    ///
    /// Fails when `tinted` is not asked.
    #[test]
    fn a_spark_glows_in_the_colour_it_is_drawn_in() {
        let mut cloud = particles(500.0, 0.0, 255);
        for sprite in &mut cloud.sprites {
            sprite.colour = [0, 0, 0, 255];
        }
        let share = |tinted| {
            let mut flame = torch();
            flame.flame.tinted = tinted;
            flame.source(&cloud, 7, false).expect("particles").share
        };
        assert!(share(true) < 1e-6 && share(false) > 0.85);

        let arg = |source| PartArgRef {
            source,
            complement: false,
        };
        let stage = |d3d_op, arg2| {
            let channel = PartChannel {
                d3d_op,
                arg1: arg(PartArg::Texture),
                arg2: arg(arg2),
            };
            PartStage {
                colour: channel,
                alpha: channel,
                slot: Some(0),
                tex_coord: PartTexCoord::Uv(0),
                plate: false,
                blit: None,
                transform: None,
                matrix: false,
                address: StageAddress::WRAP,
            }
        };
        assert!(tints(&stage(4, PartArg::Diffuse)), "texture times colour");
        assert!(!tints(&stage(2, PartArg::Current)), "the texture alone");
        assert!(tints(&stage(3, PartArg::Current)), "the colour alone");
        assert!(!tints(&stage(4, PartArg::TFactor)));
    }

    /// **SPARKS ARE NO TORCH**: a carried light falls with what its particles
    /// glow, and reaches as far; however many there are, it is no brighter than
    /// their texture.
    ///
    /// Fails when `share` is left at 1, or straight.
    #[test]
    fn few_or_faint_sparks_give_little_light() {
        let light = |count: usize, alpha: u8| {
            let mut cloud = particles(500.0, 0.0, alpha);
            cloud.reach = 40.0;
            cloud.sprites = cloud.sprites.repeat(3);
            cloud.sprites.truncate(count);
            let light = steady(&cloud);
            (light.gain, light.radius)
        };
        let (full, reach) = light(30, 255);
        let (still_full, _) = light(15, 255);
        assert!((full - still_full).abs() < 1e-4, "{full} {still_full}");
        let (few, few_reach) = light(1, 255);
        let share = (18.0 * 8.0 / 1200.0_f32).powf(0.75);
        assert!((few / full - share).abs() < 0.01, "{few} {full}");
        assert!((few_reach - reach).abs() < 1e-3, "{few_reach} {reach}");
        let (faint, _) = light(10, 25);
        assert!((faint / few - 0.985).abs() < 0.02, "{faint} {few}");
    }

    /// Fails when scattered things count like the props'.
    #[test]
    fn the_rains_splashes_are_no_light() {
        let mut splash = flame();
        splash.sample.bright = [0.29, 0.78, 0.96];
        assert!(splash.gives_light(), "a clear blue");
        let drops = || (std::iter::once([500.0, 0.0, 0.0]), 20.0);
        let mut clock = night();
        begin(&mut clock, (EYE, AHEAD), (1.6, 1.0));
        let shown = clock.lights.shown().expect("a night");
        shown.see((&splash, FIRE), drops(), Some(180.0));
        assert_eq!(shown.flames.len(), 0);
        shown.see((&flame(), FIRE), drops(), Some(180.0));
        assert_eq!(shown.flames.len(), 1, "a scattered fire");
        shown.see((&splash, FIRE), drops(), None);
        assert_eq!(shown.flames.len(), 2, "a prop's glow");
    }

    /// **A PLANT'S SPARKS PUSH NO FIRE OUT**: sixty scattered clouds of a spark
    /// or two are no light, and a prop's fire shown after them is one; a
    /// scattered fire lights as its particles glow.
    ///
    /// Fails when a scattered cloud is taken as the props' are, or there is no
    /// least share.
    #[test]
    fn scattered_sparks_leave_the_fires_their_places() {
        let lights = |glow: f32| {
            let mut clock = night();
            clock.water_hold = Some(1.0);
            frame_of(&mut clock, |shown| {
                for row in 0..6_u8 {
                    for column in 0..10_u8 {
                        let at = [
                            500.0 + 100.0 * f32::from(column),
                            100.0 * f32::from(row),
                            0.0,
                        ];
                        let sparks = Burner::Cloud(row.into(), column.into());
                        shown.see((&flame(), sparks), (std::iter::once(at), 20.0), Some(glow));
                    }
                }
                let fire = [900.0, -600.0, 0.0];
                shown.see(
                    (&flame(), Burner::Cloud(9, 0)),
                    (std::iter::once(fire), 20.0),
                    None,
                );
            })
        };
        let found = lights(6.0);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!((found[0].position[1] + 600.0).abs() < 1.0, "{found:?}");

        let one = |glow| {
            let mut clock = night();
            clock.water_hold = Some(1.0);
            let found = frame(&mut clock, 500.0, Some(glow));
            assert_eq!(found.len(), 1, "a glow of {glow}");
            found[0].gain
        };
        let (torch, half) = (one(180.0), one(60.0));
        assert!((half / torch - 0.5).abs() < 0.01, "{half} {torch}");
    }
}
