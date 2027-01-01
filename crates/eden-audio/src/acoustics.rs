//! Traced sound (**OURS**, off by default): how muffled each positional
//! voice is and how the place around the listener rings, from rays cast
//! through the map's own surfaces instead of the client's one segment a
//! voice (`crate::occlusion`) and its scripts' reverb presets
//! (`crate::reverb`).
//!
//! **This is the only module that may name `bevy_raytraced_audio`**
//! (`vendor/README.md`), whose tracer it runs. The mixing stays Eden's: a
//! voice's two gains go to its muffle (`crate::occlusion::Shelf`), the room
//! to the listener reverb (`crate::reverb_dsp`).
//!
//! - **Off the game thread**: one worker holds the surfaces within
//!   [`RADIUS`] of the listener and traces one [`Job`] at a time. The game
//!   thread sends the next one [`TRACE_MS`] after the last, [`NEW_VOICE_MS`]
//!   for a voice not traced yet, and takes what is finished.
//! - **Surfaces** come from the map ([`crate::occlusion::SightRay::surfaces`])
//!   again once the listener is [`MOVE`] from where they were taken or the
//!   map or a door changed, or it went beneath the ground or came out.
//! - **Until a voice's first answer**, past [`RADIUS`], past [`MAX_VOICES`]
//!   voices and after a worker's defect, the client's own test holds.
//!
//! - **The echo** is the ring (`crate::reverb_dsp`), as long and loud as the
//!   rays say, behind the first reflections ([`Returns`]): the energy that
//!   comes straight back off each surface a ray met, by its time and side.
//! - **The ground's material** follows its land type, the one its footstep
//!   sounds go by ([`Material::of_land`]): snow and grass swallow the most,
//!   stone and tiles the least.
//!
//! - **The air** dulls a far voice (`crate::filter::Air`), more as it is
//!   further; the client's far sounds are only quieter.
//!
//! Assumed: every hull is one middling wall material; the map names none.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use bevy_raytraced_audio::{
    AcousticMaterial, AcousticScene3d, BandAbsorption, BandGain, Emitter3d, GeometryError,
    Listener3d, ListenerTrace3d, Point3, RayKind, RayTraceSettings, ReverbEstimate, SolverPoint3d,
    Triangle3d,
};
use eden_assets::sound::Reverb;
use eden_math::Vec3;

use crate::engine::SoundHandle;
use crate::mixer::{MIN_MILLIBELS, range_to_millibels};
use crate::occlusion::SightRay;
use crate::reverb_dsp::{TAPS_MS, Taps};

/// A world unit (an inch) in metres.
pub const METRES_PER_UNIT: f32 = 0.0254;
/// How far around the listener the surfaces reach, units (~100 m).
pub const RADIUS: f32 = 4000.0;
/// How far the listener moves before they are taken again, units.
pub const MOVE: f32 = 800.0;
/// Between two traces, ms.
pub const TRACE_MS: u32 = 100;
/// The same when a voice is new, ms: a fight starts voices all the time.
pub const NEW_VOICE_MS: u32 = 50;
/// The nearest voices traced.
pub const MAX_VOICES: usize = 32;
/// Rays from the listener per trace.
pub const RAYS: u32 = 128;
/// Surfaces one ray is followed off.
pub const BOUNCES: u32 = 6;
/// Rays that also ask how much passes straight through the walls.
const THROUGH_RAYS: u32 = 8;
/// Surfaces this near a source do not hide it, metres: a sound sits in its
/// prop, a footstep on the ground.
const CLEARANCE_M: f32 = 1.0;
/// A voice's gains reach a new answer in about this long, ms.
const EASE_MS: f32 = 120.0;
/// Between two log lines, ms.
const LOG_MS: u32 = 1000;
/// How much of a new room replaces the last one.
const ROOM_EASE: f32 = 0.35;

/// The least of a voice's lows and highs a wall or a hill leaves: about what
/// the client's own occlusion leaves far off (`crate::occlusion`), which
/// never silences a voice either.
const MUFFLE_FLOOR: (f32, f32) = (0.65, 0.2);
/// How much the echoes are raised, mB, over the client's default listener with
/// its room at full: a cave's own background covers less.
const RAISED_MB: i32 = 100;

/// How strong the traced sound is, `1.0` as measured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strength {
    /// The room's level, an amplitude: 0 is dry.
    pub echo: f32,
    /// How deep a wall muffles: 0 not at all.
    pub muffle: f32,
}

impl Strength {
    /// As measured.
    pub const FULL: Self = Self {
        echo: 1.0,
        muffle: 1.0,
    };

    fn muffled(self, (low, high): (f32, f32)) -> (f32, f32) {
        let of = |gain: f32, floor: f32| gain.clamp(floor, 1.0).powf(self.muffle.max(0.0));
        (of(low, MUFFLE_FLOOR.0), of(high, MUFFLE_FLOOR.1))
    }

    /// What the air takes over `units`, dB (`crate::filter::air_loss_db`).
    pub(crate) fn aired(self, units: f32) -> f32 {
        crate::filter::air_loss_db(units) * self.muffle.max(0.0)
    }

    fn tapped(self, taps: Taps) -> Taps {
        taps.map(|sides| sides.map(|gain| gain * self.echo))
    }

    fn roomed(self, room: Reverb) -> Reverb {
        let by = if self.echo > 1.0 {
            range_to_millibels(1.0 / self.echo).saturating_neg()
        } else {
            range_to_millibels(self.echo)
        };
        Reverb {
            reflections: room.reflections.saturating_add(by),
            reverb: room.reverb.saturating_add(by),
            ..room
        }
        .clamped()
    }
}

/// One triangle of the map, world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    /// Its corners.
    pub corners: [[f32; 3]; 3],
    /// What it is made of.
    pub material: Material,
}

/// What a surface is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    /// A wall, a roof or a prop; the only one sound also passes through.
    Wall,
    /// Paved and patterned floors.
    Tiles,
    /// Rock and stone.
    Rock,
    /// Planks.
    Wood,
    /// Bare dirt and gravel.
    Dirt,
    /// Damp soil and moss.
    Soil,
    /// Sand.
    Sand,
    /// Grass.
    Grass,
    /// Snow.
    Snow,
    /// Ground of no one material.
    Mixed,
}

/// Takes the surfaces, on the worker: hulls by the hundred are cut into
/// faces, too long for a frame.
pub struct Take(pub Box<dyn FnOnce() -> Vec<Surface> + Send>);

impl std::fmt::Debug for Take {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Take").finish_non_exhaustive()
    }
}

/// What one trace is asked.
#[derive(Debug)]
pub struct Job {
    /// The surfaces from now on; `None` keeps the last.
    pub surfaces: Option<Take>,
    /// The listener, world units.
    pub listener: Vec3,
    /// The voices, world units.
    pub voices: Vec<Vec3>,
}

/// What it answered: nothing for a job with a place that is not a number.
#[derive(Clone, Debug, Default)]
pub struct Answer {
    /// Each voice's low and high gain, in the job's order.
    pub voices: Vec<(f32, f32)>,
    /// The room, `None` for a listener the tracer cannot place.
    pub room: Option<ReverbEstimate>,
    /// What the surfaces around send back first.
    pub returns: Returns,
}

/// What comes back around each of [`TAPS_MS`]: the energy, and with it as
/// its length the way it comes from (`x, y, z`).
pub type Returns = [[f32; 4]; TAPS_MS.len()];

/// A traced room as the listener hears it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// Its reverb.
    pub reverb: Reverb,
    /// Its first reflections.
    pub taps: Taps,
}

/// The speed of sound, m/s.
const SOUND_M_S: f64 = 343.0;
/// A returned energy's gain (its square root's): with it the reflections of
/// a cave carry about twice its ring.
const TAP_SCALE: f32 = 5.0;
/// The gain of the open's reflections next to a closed place's. Assumed: the
/// bare ground alone answers, and it is heard with every step anyway.
const OPEN_TAPS: f32 = 0.35;
/// How far to its side a reflection is panned.
const TAP_WIDTH: f32 = 0.7;

/// The recorded bounce points that see the listener, as [`Returns`]: each
/// scatters its ray's energy, of which `1/r²` arrives.
#[expect(
    clippy::cast_possible_truncation,
    clippy::arithmetic_side_effects,
    reason = "metres and shares of 1; f32 vector maths"
)]
fn returns(trace: &ListenerTrace3d, listener: Vec3) -> Returns {
    let mut out = Returns::default();
    let world = |p: SolverPoint3d| {
        Vec3::new(p.x_m() as f32, p.y_m() as f32, p.z_m() as f32) * (1.0 / METRES_PER_UNIT)
    };
    let last = TAPS_MS.last().copied().unwrap_or(0.0) * 1.1;
    let segments = trace.segments().iter();
    for s in segments.filter(|s| s.kind() == RayKind::Echo) {
        let metres = s.length_m();
        let ms = ((s.start_distance_m() + metres) / SOUND_M_S * 1000.0) as f32;
        let nearest = out
            .iter_mut()
            .zip(TAPS_MS)
            .min_by(|a, b| (a.1 - ms).abs().total_cmp(&(b.1 - ms).abs()));
        if let Some(([energy, x, y, z], _)) = nearest
            && ms <= last
        {
            #[expect(clippy::cast_precision_loss, reason = "a small constant")]
            let share = s.energy() / (metres.max(1.0) as f32).powi(2) / RAYS as f32;
            *energy += share;
            if let Some(way) = (world(s.start()) - listener).normalize() {
                *x += way.x * share;
                *y += way.y * share;
                *z += way.z * share;
            }
        }
    }
    out
}

/// `returns` as gains to each side of `listener`.
fn taps_of(returns: &Returns, listener: &crate::listener::Listener) -> Taps {
    returns.map(|[energy, x, y, z]| {
        let from = Vec3::new(x, y, z);
        let gain = energy.max(0.0).sqrt() * TAP_SCALE;
        // One way only pans fully, from all around not at all.
        let one_way = (from.length() / energy.max(f32::MIN_POSITIVE)).min(1.0);
        let pan = crate::listener::pan_toward(listener, from) * one_way * TAP_WIDTH;
        [gain * (1.0 - pan).sqrt(), gain * (1.0 + pan).sqrt()]
    })
}

/// The tracer and its surfaces. [`Acoustics`] runs one on its worker.
#[derive(Debug, Default)]
pub struct Tracer {
    scene: AcousticScene3d,
    trace: ListenerTrace3d,
}

impl Tracer {
    /// One trace.
    pub fn run(&mut self, job: Job) -> Answer {
        if let Some(Take(surfaces)) = job.surfaces {
            self.scene = scene(&surfaces());
        }
        let (Ok(listener), Ok(settings)) = (point(job.listener), settings()) else {
            return Answer::default();
        };
        let sources: Result<Vec<Emitter3d>, GeometryError> = job
            .voices
            .iter()
            .map(|&at| Emitter3d::new(point(at)?).try_with_clearance(CLEARANCE_M))
            .collect();
        let Ok(sources) = sources else {
            return Answer::default();
        };
        self.scene.trace_listener(
            Listener3d::new(listener),
            &sources,
            settings,
            &mut self.trace,
        );
        Answer {
            voices: self
                .trace
                .sources()
                .iter()
                .map(|heard| (heard.filter().gain_lf(), heard.filter().gain_hf()))
                .collect(),
            room: Some(self.trace.reverb()),
            returns: returns(&self.trace, job.listener),
        }
    }

    /// The triangles held.
    #[must_use]
    pub const fn triangles(&self) -> usize {
        self.scene.triangle_count()
    }
}

fn settings() -> Result<RayTraceSettings, GeometryError> {
    RayTraceSettings::default()
        .try_with_ray_count(RAYS)?
        .with_max_bounces(BOUNCES)
        .with_permeation_ray_count(THROUGH_RAYS)
        .with_recorded_rays(true)
        .try_with_escape_distance(f64::from(RADIUS * METRES_PER_UNIT))
}

fn point(p: Vec3) -> Result<Point3, GeometryError> {
    Point3::try_new(
        p.x * METRES_PER_UNIT,
        p.y * METRES_PER_UNIT,
        p.z * METRES_PER_UNIT,
    )
}

/// What a wall, a roof or a prop lets through one face (a hull has two), an
/// amplitude, low to high.
const WALL_THROUGH: [f32; 3] = [0.45, 0.25, 0.12];

impl Material {
    /// The ground of a map cell of `land` type
    /// (`eden_assets::map::TileFlags::land_type`), named after the textures
    /// the maps give it. A type with no one material is [`Self::Mixed`].
    #[must_use]
    pub const fn of_land(land: u8) -> Self {
        match land {
            1 | 13 => Self::Dirt,
            2 => Self::Tiles,
            3 => Self::Rock,
            4 => Self::Grass,
            5 => Self::Soil,
            6 => Self::Sand,
            7 | 10 => Self::Wood,
            11 => Self::Snow,
            _ => Self::Mixed,
        }
    }

    /// The energy one bounce takes, low to high. Assumed: about what tables
    /// of building acoustics give for each; the game has no such values.
    const fn absorption(self) -> [f32; 3] {
        match self {
            Self::Wall => [0.1, 0.15, 0.25],
            Self::Tiles => [0.03, 0.05, 0.08],
            Self::Rock => [0.06, 0.1, 0.16],
            Self::Wood => [0.15, 0.12, 0.12],
            Self::Dirt => [0.15, 0.3, 0.45],
            Self::Soil => [0.2, 0.4, 0.55],
            Self::Sand => [0.2, 0.4, 0.6],
            Self::Grass => [0.2, 0.5, 0.7],
            Self::Snow => [0.45, 0.75, 0.9],
            Self::Mixed => [0.2, 0.3, 0.4],
        }
    }

    fn acoustic(self) -> Result<AcousticMaterial, GeometryError> {
        let [low, mid, high] = self.absorption();
        let material = AcousticMaterial::new(BandAbsorption::try_new(low, mid, high)?);
        if self != Self::Wall {
            return Ok(material);
        }
        let [low, mid, high] = WALL_THROUGH;
        material.try_with_transmission(BandGain::try_new(low, mid, high)?)
    }
}

/// The scene of `surfaces`, the ones without an area left out.
fn scene(surfaces: &[Surface]) -> AcousticScene3d {
    let mut scene = AcousticScene3d::default();
    for s in surfaces {
        let [a, b, c] = s.corners.map(|[x, y, z]| point(Vec3::new(x, y, z)));
        if let (Ok(a), Ok(b), Ok(c), Ok(material)) = (a, b, c, s.material.acoustic())
            && let Ok(t) = Triangle3d::try_new([a, b, c], material)
        {
            scene.add_triangle(t);
        }
    }
    scene
}

/// The share of a traced room's ring that is heard. Assumed: the hulls are
/// bare boxes, where a real room has cloth, people and corners that soak
/// sound up.
const RING_SHARE: f32 = 0.6;
/// The longest ring, s.
const RING_MAX_S: f32 = 2.5;
/// The most the highs ring next to the mids. The client's presets for stone
/// and wood lie at 0.3 to 0.8, those for the open at 0.2 to 0.3.
const RING_HIGHS: f32 = 0.45;
/// The share of rays lost to the sky up to which a place counts as closed (a
/// cave with its mouths), and from which as open.
const SKY: (f32, f32) = (0.5, 0.95);
/// The highs of the room between walls and in the open, mB: about the
/// client's stone rooms and its plains.
const ROOM_HIGHS: (f32, f32) = (-1000.0, -2000.0);
/// What the open still gives back over any ground, off hills and trees the
/// trace does not reach: its level, mB, and its ring, s.
const OPEN: (i32, f32) = (-600, 1.2);

/// When the ring sets in, s after the sound: at once, as the reflections do.
const RING_DELAY_S: f32 = 0.012;

/// How open a traced room is, `0..=1` ([`SKY`]).
fn openness(room: &ReverbEstimate) -> f32 {
    ((room.outdoor_fraction() - SKY.0) / (SKY.1 - SKY.0)).clamp(0.0, 1.0)
}

/// The listener reverb of a traced room: the client's default listener, its
/// times the room's and its level lowered by how little comes back
/// (little in the open, [`SKY`], [`OPEN`]), its highs cut and its
/// echoes run together as in the client's presets.
#[must_use]
pub fn reverb_of(room: &ReverbEstimate) -> Reverb {
    let base = Reverb::DEFAULT;
    let rings = room.decay_time_s().max(0.1);
    let open = openness(room);
    let level = |mb: i32, gain: f32| {
        mb.saturating_add(RAISED_MB)
            .saturating_add(range_to_millibels(gain))
    };
    // No ground at all is a map still loading.
    let least = if room.early_gain() > 0.0 {
        OPEN.0
    } else {
        MIN_MILLIBELS
    };
    #[expect(clippy::cast_possible_truncation, reason = "mB in -2000..=-1000")]
    let room_hf = eased(ROOM_HIGHS.0, ROOM_HIGHS.1, open) as i32;
    Reverb {
        room: 0,
        room_hf,
        decay_time: (rings * RING_SHARE).clamp(eased(0.1, OPEN.1, open), RING_MAX_S),
        decay_hf_ratio: (room.decay_high_s() / rings).min(RING_HIGHS),
        decay_lf_ratio: room.decay_low_s() / rings,
        reflections_delay: 0.0,
        reverb_delay: RING_DELAY_S,
        reverb: level(base.reverb, room.wet_gain() * (1.0 - open)).max(least),
        diffusion: 1.0,
        ..base
    }
    .clamped()
}

/// `from` moved `share` of the way to `to`.
fn eased(from: f32, to: f32, share: f32) -> f32 {
    from + (to - from) * share
}

/// A voice's gains, now and where they go.
#[derive(Clone, Copy, Debug)]
struct Heard {
    now: (f32, f32),
    to: (f32, f32),
}

/// The game thread's side. See the module docs.
pub(crate) struct Acoustics {
    jobs: Sender<Job>,
    answers: Receiver<Answer>,
    /// A job is out.
    busy: bool,
    /// Its voices.
    asked: Vec<SoundHandle>,
    /// The worker is gone.
    dead: bool,
    sent_ms: Option<u32>,
    /// Where the surfaces were taken, the map's version then and whether that
    /// was beneath the ground.
    taken: Option<(Vec3, u64, bool)>,
    heard: BTreeMap<SoundHandle, Heard>,
    room: Option<Reverb>,
    returns: Returns,
    /// The last answer logged, ms.
    logged_ms: u32,
    /// How strong it is.
    pub(crate) strength: Strength,
}

impl std::fmt::Debug for Acoustics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Acoustics")
            .field("busy", &self.busy)
            .field("dead", &self.dead)
            .field("heard", &self.heard.len())
            .finish_non_exhaustive()
    }
}

impl Acoustics {
    /// Starts the worker; `None` if its thread will not start.
    pub(crate) fn spawn() -> Option<Self> {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (answer_tx, answers) = mpsc::channel();
        std::thread::Builder::new()
            .name("eden-audio-trace".to_owned())
            .spawn(move || {
                let mut tracer = Tracer::default();
                while let Ok(job) = job_rx.recv() {
                    // A defect ends the worker: the client's test takes over.
                    let run = std::panic::AssertUnwindSafe(|| tracer.run(job));
                    let Ok(answer) = std::panic::catch_unwind(run) else {
                        return;
                    };
                    if answer_tx.send(answer).is_err() {
                        return;
                    }
                }
            })
            .inspect_err(|e| tracing::warn!(error = %e, "audio: cannot start the trace worker"))
            .ok()?;
        Some(Self {
            jobs,
            answers,
            busy: false,
            asked: Vec::new(),
            dead: false,
            sent_ms: None,
            taken: None,
            heard: BTreeMap::new(),
            room: None,
            returns: Returns::default(),
            logged_ms: 0,
            strength: Strength::FULL,
        })
    }

    /// One frame: takes a finished answer, moves the gains and sends the
    /// next job when one is due. `voices` are the positional ones.
    pub(crate) fn update(
        &mut self,
        sight: &dyn SightRay,
        listener: Vec3,
        mut voices: Vec<(SoundHandle, Vec3)>,
        (now_ms, dt_ms): (u32, u32),
    ) {
        match self.answers.try_recv() {
            Ok(answer) => {
                self.take(&answer);
                if now_ms.wrapping_sub(self.logged_ms) >= LOG_MS {
                    self.logged_ms = now_ms;
                    self.log(&answer, listener);
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) if self.dead => {}
            Err(TryRecvError::Disconnected) => {
                tracing::warn!("audio: the trace worker ended; the plain test takes over");
                self.dead = true;
                self.heard.clear();
                self.room = None;
            }
        }
        if self.dead {
            return;
        }
        let distance = |at: Vec3| crate::listener::distance_sq_between(listener, at);
        voices.retain(|&(_, at)| distance(at) <= RADIUS * RADIUS);
        voices.sort_by(|a, b| distance(a.1).total_cmp(&distance(b.1)));
        voices.truncate(MAX_VOICES);
        self.heard
            .retain(|handle, _| voices.iter().any(|(h, _)| h == handle));
        #[expect(clippy::cast_precision_loss, reason = "a frame's milliseconds")]
        let share = 1.0 - (-(dt_ms as f32) / EASE_MS).exp();
        for h in self.heard.values_mut() {
            h.now = (eased(h.now.0, h.to.0, share), eased(h.now.1, h.to.1, share));
        }
        let new = voices.iter().any(|(h, _)| !self.heard.contains_key(h));
        let gap = if new { NEW_VOICE_MS } else { TRACE_MS };
        let due = self.sent_ms.is_none_or(|at| now_ms.wrapping_sub(at) >= gap);
        if self.busy || !due {
            return;
        }
        let (version, under) = (sight.surfaces_version(), sight.under_ground(listener));
        let stale = self
            .taken
            .is_none_or(|(at, v, u)| v != version || u != under || distance(at) > MOVE * MOVE);
        let surfaces = stale.then(|| {
            self.taken = Some((listener, version, under));
            sight.surfaces(listener, RADIUS)
        });
        self.sent_ms = Some(now_ms);
        let (asked, voices) = voices.into_iter().unzip();
        self.asked = asked;
        self.busy = self
            .jobs
            .send(Job {
                surfaces,
                listener,
                voices,
            })
            .is_ok();
    }

    fn log(&self, answer: &Answer, listener: Vec3) {
        let muffled = answer.voices.iter().filter(|v| v.1 < 0.5).count();
        tracing::debug!(
            ?listener,
            open = answer.room.map(ReverbEstimate::outdoor_fraction),
            reverb = self.room.map(|r| r.reverb),
            decay = self.room.map(|r| r.decay_time),
            voices = answer.voices.len(),
            muffled,
            first_back = self.returns.iter().map(|[energy, ..]| energy).sum::<f32>(),
            strength = ?self.strength,
            "audio: traced"
        );
    }

    fn take(&mut self, answer: &Answer) {
        self.busy = false;
        for (&handle, &to) in self.asked.iter().zip(&answer.voices) {
            self.heard
                .entry(handle)
                .and_modify(|h| h.to = to)
                .or_insert(Heard { now: to, to });
        }
        if let Some(room) = &answer.room {
            let new = reverb_of(room);
            let first = self.room.is_none();
            let share = if first { 1.0 } else { ROOM_EASE };
            let level = eased(1.0, OPEN_TAPS, openness(room)).powi(2);
            let new_returns = answer.returns.iter().flatten();
            for (old, to) in self.returns.iter_mut().flatten().zip(new_returns) {
                *old = eased(*old, to * level, share);
            }
            self.room = Some(match self.room {
                None => new,
                Some(old) => room_toward(&old, &new),
            });
        }
    }

    /// A voice's low and high gain, `None` before its first answer.
    pub(crate) fn gains(&self, handle: SoundHandle) -> Option<(f32, f32)> {
        self.heard
            .get(&handle)
            .map(|h| self.strength.muffled(h.now))
    }

    /// The listener reverb, `None` before the first answer.
    pub(crate) fn room(&self, listener: &crate::listener::Listener) -> Option<Room> {
        self.room.map(|r| Room {
            reverb: self.strength.roomed(r),
            taps: self.strength.tapped(taps_of(&self.returns, listener)),
        })
    }
}

/// `old` moved [`ROOM_EASE`] of the way to `new`.
fn room_toward(old: &Reverb, new: &Reverb) -> Reverb {
    let f = |a: f32, b: f32| eased(a, b, ROOM_EASE);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "millibels in -10000..=2000"
    )]
    let mb = |a: i32, b: i32| f(a as f32, b as f32).round() as i32;
    Reverb {
        room_hf: mb(old.room_hf, new.room_hf),
        decay_time: f(old.decay_time, new.decay_time),
        decay_hf_ratio: f(old.decay_hf_ratio, new.decay_hf_ratio),
        decay_lf_ratio: f(old.decay_lf_ratio, new.decay_lf_ratio),
        reverb: mb(old.reverb, new.reverb),
        ..*new
    }
}

#[cfg(test)]
mod tests;
