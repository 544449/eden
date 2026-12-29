//! The precipitation's
//! draw. Steps `eden_client::weather::precip::Particles` on the weather's
//! clock, culls them to the view cone and hands the scene its weather list
//! (`Scene::set_weather_particles`, drawn unsorted): rain as streaks along
//! the fall, snow as camera-facing flakes, splashes as streaks standing on
//! the ground, settled flakes flat on it.
//!
//! **Off is free:** with no precipitation in the frame and nothing alive,
//! [`PrecipDraw::draw`] returns before touching anything; the scene's list is
//! emptied once, on the change.
//!
//! **The ground** is GWToolbox's `RawGroundZAt` (`WeatherModule.cpp`
//! 451–461): the highest surface at a point over the terrain and every prop
//! plane ([`PlaneGround`], over the agent view's pick world,
//! `agent_view::api::map_pick`), so a bridge or a walkable roof stops the rain.
//! While there is no pick (a map still loading, or the pick failed) the
//! map's terrain altitude stands in (`MapLoader::footprint_ground`,
//! the map's height query); the field is reseeded when the pick arrives.
//!
//! **The textures** are the client's own (GWToolbox's ids, `WeatherModule.cpp`
//! 116–118): `0x1997d` the raindrop, `0xca1a` the snowflake, `0x1baa1` the
//! 4 × 4 splash sheet; decoded once per map and uploaded as atlases.
//!
//! **Soft:** the dust band's puffs and the dust streaks fade where they meet
//! the scene ([`soft_flags`]); GWToolbox's puffs have no fade.
//!
//! Source: the texture ids, the quads' axes and UV flips from
//! GWToolbox++ `WeatherModule.cpp` (`origin/dev` `e49e6ad6f`,
//! `AppendRainInstances` 724–744, `AppendSplashes` 748–766,
//! `AppendSettledInstances` 769–780).

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use eden_client::SceneTexture;
use eden_client::map_content::foliage::FoliageTerrain;
use eden_client::map_content::geometry::MapLoader;
use eden_client::pick::{MapPick, POINT_RADIUS};
use eden_client::weather::band::Band;
use eden_client::weather::precip::{self, Particles, StepInput};
use eden_client::weather::wind::SharedWind;
use eden_client::weather::{FogBand, Precip, Precipitation, WeatherFrame};
use eden_render::scene::particles::{ParticleBatch, SlotClamp, Sprite, SpriteShape};
use std::sync::Arc;

use eden_math::v3::sub;
use eden_pathing::MapPoint;
use eden_render::shadow::occlusion::{OcclusionHeights, height_at_any};
use eden_render::{DrawBand, ScenePose, StageMaterial};

/// The raindrop (`kRaindropFileId`, 115).
pub const RAIN_TEXTURE: u32 = eden_client::props::effects::RAINDROP_TEXTURE;
/// The snowflake (`kSnowflakeFileId`, 116).
pub const SNOW_TEXTURE: u32 = eden_client::props::effects::SNOWFLAKE_TEXTURE;
/// The splash sheet (`kSplashFileId`, 117).
pub const SPLASH_TEXTURE: u32 = 0x1_baa1;
/// The files the materials are made of.
pub const TEXTURES: [u32; 3] = [RAIN_TEXTURE, SNOW_TEXTURE, SPLASH_TEXTURE];
/// After textures that did not load, how long until they are read again (a
/// download may fail once).
const RETRY: Duration = Duration::from_secs(30);
/// The draw band of a transparent material, as the quest ribbon's.
const TRANSPARENT_BAND: u8 = 11;
/// `D3DBLEND_SRCALPHA` / `D3DBLEND_INVSRCALPHA`.
const SRC_ALPHA: u32 = 5;
const INV_SRC_ALPHA: u32 = 6;
/// The Ground sprite's corners lie half its size from its centre on a
/// diagonal: this size gives GWToolbox's settled square of side
/// [`precip::SETTLE_SIZE`].
const GROUND_SIDE: f32 = std::f32::consts::SQRT_2;
/// A billboard quad's UVs, corner by corner (`particle.vert`'s order, top
/// first).
const UVS: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
/// The generated textures' ids in the material's slot map (no
/// `.dat` file has them; past any file id).
const PUFF_TEXTURE: u32 = 0xED00_0001;
const DUST_TEXTURE: u32 = 0xED00_0002;
/// A dust streak is this many times longer than wide (`untuned`).
const DUST_STREAK: f32 = 6.0;
/// A rain streak's UVs: V flipped, so the texture's foot runs down the fall
/// (`weather_instanced_vs.hlsl`'s `flags.x`).
const RAIN_UVS: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];

/// The three materials, on the scene they were uploaded to.
#[derive(Clone, Copy, Debug)]
struct Materials {
    rain: StageMaterial,
    snow: StageMaterial,
    splash: StageMaterial,
    /// GWToolbox's soft puff (`BuildCloudTexture`), generated.
    puff: Option<StageMaterial>,
    /// A soft dust streak, generated.
    dust: Option<StageMaterial>,
}

/// The condition fading out through a switch: its
/// own particles and band, drawn at its share beside the frame's.
#[derive(Default)]
struct Fading {
    particles: Particles,
    band: Band,
    /// The condition they belong to.
    of: Option<usize>,
}

/// The precipitation's draw state on one surface.
#[derive(Default)]
pub struct PrecipDraw {
    particles: Particles,
    /// The airborne dust's band of puffs.
    band: Band,
    /// The condition `particles` and `band` belong to.
    of: Option<usize>,
    /// The outgoing condition's, through a switch.
    fading: Fading,
    /// Opened on the first precipitation; `Some(None)`: it would not open.
    #[allow(
        clippy::option_option,
        reason = "three answers: not yet, refused, open"
    )]
    loader: Option<Option<MapLoader>>,
    /// The map the ground and materials belong to, and its terrain.
    ground: Option<(u32, Ground)>,
    /// `None`: not uploaded on this map yet; `Some(None)`: refused.
    #[allow(
        clippy::option_option,
        reason = "three answers: not yet, refused, uploaded"
    )]
    materials: Option<Option<Materials>>,
    /// [`TEXTURES`] on their way.
    textures: Reading<SceneTexture>,
    /// A headless shot: its frame waits for the textures.
    pub waits: bool,
    /// The scene holds a non-empty weather list.
    drawn: bool,
    /// The field was seeded over the occlusion map's heights.
    occluded: bool,
}

impl std::fmt::Debug for PrecipDraw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrecipDraw")
            .field("drops", &self.particles.drops().len())
            .field("drawn", &self.drawn)
            .finish_non_exhaustive()
    }
}

/// Where the drops land.
enum Ground {
    /// Over the pick world: the terrain and the prop planes.
    Planes(PlaneGround),
    /// The terrain alone, while there is no pick (`None`: it would not
    /// decode either; drops land at GWToolbox's `recycle_below`).
    Terrain(Option<FoliageTerrain>),
}

/// GWToolbox's `RawGroundZAt` over a [`MapPick`]: of the terrain and every
/// prop plane whose deck covers the point, the highest surface (up is `−Z`:
/// the least `z`); a plane is asked only inside its deck's `x, y` bounds.
pub struct PlaneGround {
    /// Each prop plane and its deck's bounds, `[x0, y0, x1, y1]`.
    planes: Vec<(u32, [f32; 4])>,
}

impl PlaneGround {
    /// The prop planes of `pick`, bounded once (`MapPick::plane_triangles`).
    pub fn of(pick: &MapPick) -> Self {
        let planes = pick
            .plane_triangles()
            .into_iter()
            .filter_map(|(plane, corners)| {
                let first = corners.first()?;
                let bounds = corners.iter().fold(
                    [first[0], first[1], first[0], first[1]],
                    |[x0, y0, x1, y1], c| [x0.min(c[0]), y0.min(c[1]), x1.max(c[0]), y1.max(c[1])],
                );
                Some((plane, bounds))
            })
            .collect();
        Self { planes }
    }

    /// The highest surface at `(x, y)`: the terrain's (plane 0) and each
    /// covering prop plane's map altitude query; `None` where none answers.
    pub fn highest(&self, pick: &MapPick, [x, y]: [f32; 2]) -> Option<f32> {
        let at = |plane| pick.altitude_known(MapPoint::new(x, y, plane), POINT_RADIUS);
        self.planes
            .iter()
            .filter(|(_, [x0, y0, x1, y1])| x >= *x0 && x <= *x1 && y >= *y0 && y <= *y1)
            .filter_map(|&(plane, _)| at(plane))
            .chain(at(0))
            .reduce(f32::min)
    }
}

/// The generated textures' side, texels.
const GENERATED_SIDE: u32 = 64;

/// GWToolbox `BuildCloudTexture` (888–918): white, a radial alpha
/// `(1 − r)²`, RGBA8.
fn puff_texture() -> Vec<u8> {
    generated(|dx, dy| {
        let a = (1.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
        a * a
    })
}

/// A soft dust streak, opaque along its centre line (`v`, the streak's length)
/// and fading across it and toward both ends.
fn dust_texture() -> Vec<u8> {
    generated(|dx, dy| {
        let across = (1.0 - dx.abs()).clamp(0.0, 1.0);
        let along = (1.0 - dy.abs()).clamp(0.0, 1.0);
        across * across * along.sqrt() * 0.8
    })
}

/// A white [`GENERATED_SIDE`]² RGBA8 texture whose alpha is `alpha(dx, dy)`,
/// `dx, dy` in `−1..=1` across it.
fn generated(alpha: impl Fn(f32, f32) -> f32) -> Vec<u8> {
    #[allow(clippy::cast_precision_loss, reason = "a 64-texel side")]
    let c = (GENERATED_SIDE - 1) as f32 * 0.5;
    let mut out = Vec::new();
    for y in 0..GENERATED_SIDE {
        for x in 0..GENERATED_SIDE {
            #[allow(clippy::cast_precision_loss, reason = "a 64-texel side")]
            let (dx, dy) = ((x as f32 - c) / c, (y as f32 - c) / c);
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped to 0..=255 first"
            )]
            let a = (alpha(dx, dy).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            out.extend_from_slice(&[255, 255, 255, a]);
        }
    }
    out
}

/// Where a drop lands: the higher (up is `−Z`: the lesser `z`) of
/// the occlusion map's top surface (a roof, a canopy) and the CPU ground
/// (the pick planes, else the terrain), either alone where the other has
/// none.
fn landing(occluder: Option<f32>, ground: Option<f32>) -> Option<f32> {
    match (occluder, ground) {
        (Some(top), Some(below)) => Some(top.min(below)),
        (top, below) => top.or(below),
    }
}

/// The view a frame draws from.
#[derive(Clone, Copy, Debug)]
pub struct PrecipView {
    /// The camera.
    pub pose: ScenePose,
    /// Width over height.
    pub aspect: f32,
    /// The vertical field of view, radians.
    pub fov_y: f32,
}

fn normalized(v: [f32; 3]) -> [f32; 3] {
    let l = v[0].mul_add(v[0], v[1].mul_add(v[1], v[2] * v[2])).sqrt();
    if l > 1e-6 {
        v.map(|c| c / l)
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// `rgba` (0..=1) times `alpha`, as bytes.
fn colour(rgba: [f32; 4], alpha: f32) -> [u8; 4] {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to a byte"
    )]
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        byte(rgba[0]),
        byte(rgba[1]),
        byte(rgba[2]),
        byte(rgba[3] * alpha),
    ]
}

/// Files read on a thread of their own, so a session that downloads them now
/// does not stand still for it.
#[derive(Debug)]
struct Reading<T> {
    /// The thread's answer, while one reads.
    answer: Option<Receiver<Vec<T>>>,
    /// Not read again before this.
    retry: Option<Instant>,
}

impl<T> Default for Reading<T> {
    fn default() -> Self {
        Self {
            answer: None,
            retry: None,
        }
    }
}

impl<T: Send + 'static> Reading<T> {
    /// All of [`TEXTURES`] as `read` gives them, once they are here; `None`
    /// until then. With one missing, `read` runs again [`RETRY`] later.
    /// `wait`: stand still for the answer.
    fn poll(
        &mut self,
        now: Instant,
        wait: bool,
        read: impl FnOnce() -> Vec<T> + Send + 'static,
    ) -> Option<Vec<T>> {
        if self.answer.is_none() {
            if self.retry.is_some_and(|at| now < at) {
                return None;
            }
            let (send, receive) = std::sync::mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("weather-textures".to_owned())
                .spawn(move || {
                    // No one listens when the weather is gone by now.
                    let _ = send.send(read());
                });
            if let Err(error) = spawned {
                eden_base::report(&format_args!(
                    "weather: no thread for its textures: {error}"
                ));
            }
            self.answer = Some(receive);
        }
        let answer = self.answer.as_ref()?;
        let files = if wait {
            answer.recv().unwrap_or_default()
        } else {
            match answer.try_recv() {
                Ok(files) => files,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Vec::new(),
            }
        };
        self.answer = None;
        if files.len() == TEXTURES.len() {
            self.retry = None;
            return Some(files);
        }
        // Said once, not at every try.
        let again = now.checked_add(RETRY).unwrap_or(now);
        if self.retry.replace(again).is_none() {
            eden_base::report(&format_args!(
                "weather: {} of the precipitation's {} textures loaded; none is drawn until all do",
                files.len(),
                TEXTURES.len()
            ));
        }
        None
    }
}

impl PrecipDraw {
    /// A map was (re)loaded onto the scene: its atlases and ground are new,
    /// and nothing falls until the next step reseeds.
    pub fn forget(&mut self) {
        self.particles.clear();
        self.band = Band::default();
        self.fading = Fading::default();
        self.ground = None;
        self.materials = None;
        self.drawn = false;
        self.occluded = false;
    }

    /// `/weather clear`: nothing falls or fades out from now on; the map's
    /// atlases and ground stay, and the next draw empties the scene's list.
    pub fn drop_falling(&mut self) {
        self.particles.clear();
        self.band = Band::default();
        self.fading = Fading::default();
    }

    /// Nothing to do this frame: no precipitation in `frame` (its outgoing
    /// condition's included), nothing alive, and the scene's weather list
    /// already empty (the weather off).
    fn idle(&self, frame: &WeatherFrame) -> bool {
        frame.layers().all(|l| l.precipitation.is_none())
            && self.particles.is_empty()
            && self.fading.particles.is_empty()
            && !self.drawn
    }

    /// Each condition keeps its own particles and
    /// band through a switch: when the frame's outgoing condition is the one
    /// `particles` held (a switch starts), or its own the one fading out held
    /// (a switch turns back), the two sets trade places.
    fn follow(&mut self, frame: &WeatherFrame) {
        let outgoing = frame.outgoing.map(|o| o.condition);
        if (outgoing.is_some() && outgoing == self.of)
            || (frame.condition.is_some() && frame.condition == self.fading.of)
        {
            std::mem::swap(&mut self.particles, &mut self.fading.particles);
            std::mem::swap(&mut self.band, &mut self.fading.band);
        }
        self.of = frame.condition;
        self.fading.of = outgoing;
    }

    /// One frame: step by `dt` (0 on a held or frozen clock), cull to `view`,
    /// hand `scene` the weather list. `dim`: the share of their colour the hour
    /// takes ([`by_hour`]). Returns at once while nothing falls or
    /// lies (weather off): no step, no scene call.
    pub fn draw(
        &mut self,
        (frame, wind): (&WeatherFrame, Option<&SharedWind>),
        (file_id, dt, pick, occlusion): (u32, f32, Option<&MapPick>, &[Arc<OcclusionHeights>]),
        airborne_dust: [bool; 2],
        scene: &mut eden_render::Scene,
        view: PrecipView,
        dim: f32,
    ) {
        if self.idle(frame) {
            return;
        }
        self.follow(frame);
        // The frame's condition, then the one fading out through a
        // switch (its particles and band on its own share); with none, a
        // frame with nothing falling, which empties that set.
        let quiet = WeatherFrame {
            precipitation: None,
            fog_band: None,
            outgoing: None,
            ..*frame
        };
        let layers = [
            WeatherFrame {
                outgoing: None,
                ..*frame
            },
            frame.outgoing_frame().unwrap_or(quiet),
        ];
        if layers.iter().all(|l| l.precipitation.is_none()) {
            // The condition ended: the particles go (the step empties them)
            // and the list is emptied once.
            let input = Self::step_input(frame, wind, dt, view);
            for (particles, band) in [
                (&mut self.particles, &mut self.band),
                (&mut self.fading.particles, &mut self.fading.band),
            ] {
                particles.step(frame, &input, &mut |_| None);
                band.step(None, (input.wind_dir, &|_| 0.0), [0.0, 0.0], dt);
            }
            scene.set_weather_particles(Vec::new(), Vec::new());
            self.drawn = false;
            return;
        }
        let new_map = self.ground.as_ref().map(|(id, _)| *id) != Some(file_id);
        let pick_arrived = pick.is_some() && matches!(self.ground, Some((_, Ground::Terrain(_))));
        // The occlusion map's first heights reseed too (a roof the
        // planes missed now stops the rain).
        let occlusion_arrived = !occlusion.is_empty() && !self.occluded;
        self.occluded = !occlusion.is_empty();
        if new_map || pick_arrived || occlusion_arrived {
            // The memoised heights go with the old source: reseed.
            self.particles.clear();
            self.fading.particles.clear();
            if new_map {
                self.materials = None;
            }
            let ground = match pick {
                Some(pick) => Ground::Planes(PlaneGround::of(pick)),
                None => Ground::Terrain(self.loader().and_then(|l| l.footprint_ground(file_id))),
            };
            self.ground = Some((file_id, ground));
        }
        let ground = self.ground.as_ref().map(|(_, g)| g);
        // Each puff rides the shared wind's gust where it is (its front
        // included); a camera-relative wind has none, as before.
        let gust_at = |p: [f32; 2]| shared(frame, wind).map_or(0.0, |w| w.gust_at(p));
        let mut focus_z = [0.0; 2];
        for ((particles, band), (layer, (dust, z))) in [
            (&mut self.particles, &mut self.band),
            (&mut self.fading.particles, &mut self.fading.band),
        ]
        .into_iter()
        .zip(layers.iter().zip(airborne_dust.iter().zip(&mut focus_z)))
        {
            let input = Self::step_input(layer, wind, dt, view);
            *z = input.focus[2];
            // The fall's speed rides the map-wide gust.
            // The rain leans with the wind.
            let gusted = tilted(&gusted(layer, wind), wind, *dust);
            particles.step(&gusted, &input, &mut |point| {
                let below = match ground {
                    Some(Ground::Planes(planes)) => {
                        pick.and_then(|pick| planes.highest(pick, point))
                    }
                    Some(Ground::Terrain(terrain)) => {
                        terrain.as_ref().and_then(|t| t.altitude(point))
                    }
                    None => None,
                };
                // The occluder straight above the
                // landing point (the maps look straight down).
                landing(height_at_any(occlusion, point), below)
            });
            // A dust condition's band of puffs, on the same focus and wind.
            let fog_band = layer.fog_band.filter(|_| *dust);
            band.step(
                fog_band.as_ref(),
                (input.wind_dir, &gust_at),
                [input.focus[0], input.focus[1]],
                dt,
            );
        }
        let Some(materials) = self.materials(scene) else {
            return;
        };
        let batches = self.layer_batches(
            &layers,
            (airborne_dust, focus_z),
            wind,
            &materials,
            view,
            dim,
        );
        self.drawn = !batches.is_empty();
        let soft = soft_flags(&batches, &materials);
        scene.set_weather_particles(batches, soft);
    }

    /// This frame's batches, the frame's condition's then the
    /// outgoing one's: each one's falling particles, splashes and settled
    /// flakes, and a dust condition's puffs at its `focus_z`. `dim`: [`by_hour`]'s.
    fn layer_batches(
        &self,
        layers: &[WeatherFrame; 2],
        (airborne_dust, focus_z): ([bool; 2], [f32; 2]),
        wind: Option<&SharedWind>,
        materials: &Materials,
        view: PrecipView,
        dim: f32,
    ) -> Vec<ParticleBatch> {
        let mut batches = Vec::new();
        for ((particles, band), (layer, (dust, z))) in [
            (&self.particles, &self.band),
            (&self.fading.particles, &self.fading.band),
        ]
        .into_iter()
        .zip(layers.iter().zip(airborne_dust.iter().zip(focus_z)))
        {
            let first = batches.len();
            let layer = &tilted(layer, wind, *dust);
            if let Some(p) = layer.precipitation {
                batches.extend(Self::batches(
                    particles,
                    &p,
                    (layer, wind),
                    materials,
                    (view, *dust),
                ));
            }
            let fog_band = layer.fog_band.filter(|_| *dust);
            if let (Some(fog_band), Some(puff)) = (fog_band.as_ref(), materials.puff.as_ref()) {
                push(
                    &mut batches,
                    puff,
                    Self::puff_sprites(band, fog_band, z, view),
                );
            }
            by_hour(batches.iter_mut().skip(first), materials, (dim, *dust));
        }
        batches
    }

    /// The band's puffs in the view as billboards (GWToolbox
    /// `AppendCloudCoverInstances`): `focus_z` minus each puff's height, its
    /// tint feathered at the band's edges.
    fn puff_sprites(puffs: &Band, band: &FogBand, focus_z: f32, view: PrecipView) -> Vec<Sprite> {
        let eye = view.pose.eye;
        let forward = normalized(sub(view.pose.target, eye));
        puffs
            .puffs()
            .iter()
            .filter_map(|puff| {
                let [x, y] = puff.position;
                let centre = [x, y, focus_z - puff.height];
                precip::in_front(centre, eye, forward).then(|| Sprite {
                    centre,
                    size: band.puff_size,
                    colour: colour(band.tint, Band::alpha(band, puff)),
                    uvs: UVS,
                    shape: SpriteShape::Billboard,
                })
            })
            .collect()
    }

    /// The step's focus (the camera or its focus, per the condition), `dt`
    /// and the wind's heading ([`wind_dir`], under the camera's yaw for a
    /// camera-relative wind).
    fn step_input(
        frame: &WeatherFrame,
        wind: Option<&SharedWind>,
        dt: f32,
        view: PrecipView,
    ) -> StepInput {
        let on_camera = frame.precipitation.is_some_and(|p| p.center_on_camera);
        let forward = sub(view.pose.target, view.pose.eye);
        StepInput {
            focus: if on_camera {
                view.pose.eye
            } else {
                view.pose.target
            },
            dt,
            wind_dir: wind_dir(frame, wind, forward[1].atan2(forward[0]).to_degrees()),
        }
    }

    /// The asset chain, opened once (`crate::map_load::loaders::session_map_loader`).
    fn loader(&mut self) -> Option<&MapLoader> {
        self.loader
            .get_or_insert_with(crate::map_load::loaders::session_map_loader)
            .as_ref()
    }

    /// The three materials on this map's scene, uploaded on first need
    /// (queued: the map's frames submit them, `Scene::queue_atlas`); `None`
    /// until all their textures are here, so nothing is drawn by halves.
    fn materials(&mut self, scene: &mut eden_render::Scene) -> Option<Materials> {
        if let Some(held) = self.materials {
            return held;
        }
        let textures = self.textures.poll(Instant::now(), self.waits, || {
            crate::map_load::loaders::session_map_loader()
                .map_or_default(|l| l.textures(TEXTURES.to_vec()))
        })?;
        let mut uploaded = BTreeMap::new();
        for texture in &textures {
            match scene.queue_atlas(texture.width(), texture.height(), texture.pixels()) {
                Ok(atlas) => {
                    uploaded.insert(texture.file_id(), atlas);
                }
                Err(error) => eden_base::report(&format_args!(
                    "weather: texture {:#x} not uploaded: {error}",
                    texture.file_id()
                )),
            }
        }
        // The generated puff and dust streak (64 x 64 RGBA).
        for (id, rgba) in [
            (PUFF_TEXTURE, puff_texture()),
            (DUST_TEXTURE, dust_texture()),
        ] {
            match scene.queue_atlas(GENERATED_SIDE, GENERATED_SIDE, &rgba) {
                Ok(atlas) => {
                    uploaded.insert(id, atlas);
                }
                Err(error) => eden_base::report(&format_args!(
                    "weather: generated texture {id:#x} not uploaded: {error}"
                )),
            }
        }
        let stages = eden_mapdraw::stage_map::StageMapper::new(scene, false);
        let material = |id: u32| {
            uploaded.contains_key(&id).then_some(())?;
            stages.sprite_material(Ok(&modulate(id)), &uploaded)
        };
        let made = (|| {
            Some(Materials {
                rain: material(RAIN_TEXTURE)?,
                snow: material(SNOW_TEXTURE)?,
                splash: material(SPLASH_TEXTURE)?,
                puff: material(PUFF_TEXTURE),
                dust: material(DUST_TEXTURE),
            })
        })();
        if made.is_none() {
            eden_base::report(&format_args!(
                "weather: the precipitation's textures were not uploaded; none is drawn"
            ));
        }
        self.materials = Some(made);
        made
    }

    /// This frame's batches: the falling particles, the splashes and the
    /// settled flakes in the view cone; empty kinds are left out.
    fn batches(
        particles: &Particles,
        p: &Precipitation,
        (frame, wind): (&WeatherFrame, Option<&SharedWind>),
        materials: &Materials,
        (view, airborne_dust): (PrecipView, bool),
    ) -> Vec<ParticleBatch> {
        // A dust condition's rain-kind drops draw as long soft dust
        // streaks on the wind, where the dust texture loaded.
        let dust = materials
            .dust
            .filter(|_| airborne_dust && p.kind == Precip::Rain);
        let eye = view.pose.eye;
        let forward = normalized(sub(view.pose.target, eye));
        let cone = precip::cone_tan_sq(view.fov_y, view.aspect);
        let seen = |at: [f32; 3]| precip::in_view(at, eye, forward, cone);
        let tint = colour(p.tint, 1.0);
        let mut out = Vec::new();

        let half = 0.5 * p.drop_size;
        let falling: Vec<Sprite> = match p.kind {
            Precip::Rain => {
                let dir = wind_dir(frame, wind, forward[1].atan2(forward[0]).to_degrees());
                let length = if dust.is_some() {
                    half * DUST_STREAK
                } else {
                    half
                };
                let axis = precip::fall_along(dir, p.tilt_degrees).map(|d| d * length);
                particles
                    .drops()
                    .iter()
                    .filter(|d| seen(d.position))
                    .map(|d| Sprite {
                        centre: d.position,
                        size: p.drop_size,
                        colour: tint,
                        uvs: RAIN_UVS,
                        shape: SpriteShape::Streak(axis),
                    })
                    .collect()
            }
            Precip::Snow => particles
                .drops()
                .iter()
                .filter(|d| seen(d.position))
                .map(|d| Sprite {
                    centre: d.position,
                    size: p.drop_size,
                    colour: tint,
                    uvs: UVS,
                    shape: SpriteShape::Billboard,
                })
                .collect(),
        };
        let falling_material = match p.kind {
            Precip::Rain => dust.unwrap_or(materials.rain),
            Precip::Snow => materials.snow,
        };
        push(&mut out, &falling_material, falling);

        let hs = 0.5 * precip::SPLASH_SIZE;
        let splashes: Vec<Sprite> = particles
            .splashes()
            .iter()
            .filter(|s| seen(s.position))
            .map(|s| {
                let [x, y, z] = s.position;
                let [u0, v0, u1, v1] = s.uv_rect();
                Sprite {
                    // Standing on the ground (up is `−Z`), lifted.
                    centre: [x, y, z - hs - precip::SPLASH_LIFT],
                    size: precip::SPLASH_SIZE,
                    colour: tint,
                    uvs: [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
                    shape: SpriteShape::Streak([0.0, 0.0, -hs]),
                }
            })
            .collect();
        push(&mut out, &materials.splash, splashes);

        let settled: Vec<Sprite> = particles
            .settled()
            .iter()
            .filter(|s| seen(s.position))
            .map(|s| {
                let [x, y, z] = s.position;
                Sprite {
                    centre: [x, y, z - precip::SPLASH_LIFT],
                    size: precip::SETTLE_SIZE * GROUND_SIDE,
                    colour: colour(p.tint, s.alpha()),
                    uvs: UVS,
                    shape: SpriteShape::Ground(0),
                }
            })
            .collect();
        push(&mut out, &materials.snow, settled);
        out
    }
}

/// One `MODULATE(texture, diffuse)` stage over `file_id`, as the quest
/// ribbon's program (`agent_view::overlays::batch`) with a texture.
fn modulate(file_id: u32) -> eden_client::part_stages::PartStages {
    use eden_client::part_stages::{
        PartArg, PartArgRef, PartChannel, PartStage, PartStages, PartTexCoord,
    };
    /// `D3DTOP_MODULATE`.
    const MODULATE: u32 = 4;
    let arg = |source| PartArgRef {
        source,
        complement: false,
    };
    let channel = PartChannel {
        d3d_op: MODULATE,
        arg1: arg(PartArg::Texture),
        arg2: arg(PartArg::Diffuse),
    };
    PartStages {
        stages: vec![PartStage {
            colour: channel,
            alpha: channel,
            slot: Some(0),
            tex_coord: PartTexCoord::Uv(0),
            plate: false,
            blit: None,
            transform: None,
            matrix: false,
            address: eden_client::part_stages::StageAddress::WRAP,
        }],
        textures: vec![Some(file_id)],
        uv_anims: None,
        tfactor_track: None,
        multi_pass: false,
        tfactor_halved: false,
        later: Vec::new(),
    }
}

/// The shared wind the
/// weather's particles ride, `None` for a camera-relative condition (GWToolbox's
/// per-condition "Wind relative to camera", `WeatherModule.cpp` 83, 1017,
/// 1431; no preset sets it, Eden does not expose it yet): it keeps the
/// heading + yaw it had before, with no gusts.
fn shared<'a>(frame: &WeatherFrame, wind: Option<&'a SharedWind>) -> Option<&'a SharedWind> {
    wind.filter(|_| !frame.wind.camera_relative)
}

/// `frame` with its fall's speed times `1 + s·g`, the shared wind's strength
/// and map-wide gust (one value a frame, not per drop): unchanged with
/// no [`shared`] wind.
fn gusted(frame: &WeatherFrame, wind: Option<&SharedWind>) -> WeatherFrame {
    let Some(wind) = shared(frame, wind) else {
        return *frame;
    };
    WeatherFrame {
        precipitation: frame.precipitation.map(|p| Precipitation {
            fall_speed: p.fall_speed * wind.strength.mul_add(wind.gust, 1.0),
            ..p
        }),
        ..*frame
    }
}

/// How far from straight down a rain leans in the strongest wind, degrees
/// (`untuned`).
pub const RAIN_WIND_TILT_MAX: f32 = 50.0;

/// A fall's tilt, degrees, in a shared wind of strength
/// `strength` (`0..=1`) and map-wide gust `gust` (about `±0.4`). A rain
/// (not a dust condition's streaks) leans at least `RAIN_WIND_TILT_MAX ×
/// strength × (1 + gust)` (clamped to `0..=1` before the scale), so a calm
/// Heavy Rain (preset 0) falls straight and a gale slants it; a preset
/// above that keeps its own. Snow and dust keep their presets (Sandstorm's
/// 85). Continuous in all three, so gusts and ramps never step it.
#[must_use]
pub fn wind_tilt(p: &Precipitation, dust: bool, strength: f32, gust: f32) -> f32 {
    if p.kind != Precip::Rain || dust {
        return p.tilt_degrees;
    }
    let blown = (strength * (1.0 + gust)).clamp(0.0, 1.0) * RAIN_WIND_TILT_MAX;
    p.tilt_degrees.max(blown)
}

/// `frame` with its fall tilted by the [`shared`] wind ([`wind_tilt`]);
/// unchanged with no shared wind (a camera-relative condition).
fn tilted(frame: &WeatherFrame, wind: Option<&SharedWind>, dust: bool) -> WeatherFrame {
    let Some(wind) = shared(frame, wind) else {
        return *frame;
    };
    WeatherFrame {
        precipitation: frame.precipitation.map(|p| Precipitation {
            tilt_degrees: wind_tilt(&p, dust, wind.strength, wind.gust),
            ..p
        }),
        ..*frame
    }
}

/// The weather particles' heading, a unit world xy vector: the [`shared`]
/// wind's `dir` (composed, from the map's azimuth toward the
/// condition's heading by the cross-fade). A camera-relative wind keeps
/// today's heading turned by the camera's `yaw_degrees`; so does a frame
/// with no shared wind.
fn wind_dir(frame: &WeatherFrame, wind: Option<&SharedWind>, yaw_degrees: f32) -> [f32; 2] {
    match shared(frame, wind) {
        Some(wind) => wind.dir,
        None => precip::heading_dir(
            frame.wind.heading_degrees
                + if frame.wind.camera_relative {
                    yaw_degrees
                } else {
                    0.0
                },
        ),
    }
}

/// The hour's darkness on what falls and blows, which no light reaches: `dim` of its
/// colour, as smoke loses (`eden_mapdraw::particle_draw::dim_sprites`), and half of it
/// for rain, its splashes and snow, as the client's own falling snow. `dust`: the
/// condition leaves dust or ash, so its flakes are ash.
fn by_hour<'a>(
    batches: impl Iterator<Item = &'a mut ParticleBatch>,
    materials: &Materials,
    (dim, dust): (f32, bool),
) {
    for batch in batches {
        let half = [materials.rain, materials.splash].contains(&batch.material)
            || (batch.material == materials.snow && !dust);
        let share = if half { 0.5 } else { 1.0 };
        eden_mapdraw::particle_draw::dim_sprites(std::slice::from_mut(batch), share * dim);
    }
}

/// (GWToolbox's puffs have no fade, `WeatherModule.cpp`): which batches fade
/// where they meet the scene (`eden_render::scene::particles::SOFT_FADE`): the
/// dust band's puffs and the dust streaks, which crossed the terrain with a
/// hard line that slid as they moved. Rain, snow, splashes and settled flakes
/// stay hard: the falling ones are small, and the fade would thin them over
/// their last stretch above the ground; the others lie on it.
fn soft_flags(batches: &[ParticleBatch], materials: &Materials) -> Vec<bool> {
    batches
        .iter()
        .map(|batch| {
            [materials.puff, materials.dust]
                .iter()
                .flatten()
                .any(|soft| *soft == batch.material)
        })
        .collect()
}

/// `sprites` as one blended, depth-tested, non-writing batch of `material`;
/// nothing for none.
fn push(out: &mut Vec<ParticleBatch>, material: &StageMaterial, sprites: Vec<Sprite>) {
    if sprites.is_empty() {
        return;
    }
    out.push(ParticleBatch {
        material: *material,
        // GWToolbox clamps both axes (`D3DSAMP_ADDRESSU/V` CLAMP).
        clamp: SlotClamp {
            u: 1,
            v: 1,
            ..SlotClamp::WRAP
        },
        blend: eden_render::Blend::from_d3d(SRC_ALPHA, INV_SRC_ALPHA),
        depth_write: false,
        depth_test: true,
        alpha_test: None,
        band: DrawBand::new(TRANSPARENT_BAND).unwrap_or(DrawBand::OPAQUE),
        sprites,
        triangles: Vec::new(),
        under: None,
    });
}

#[cfg(test)]
mod tests;
