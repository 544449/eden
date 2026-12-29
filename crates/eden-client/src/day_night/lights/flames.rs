//! Flames and coloured glows: those of the map, known once they have stayed in
//! one place, and those a character carries.
//!
//! Source: GWToolbox++ `Windows/GwForever/FlameLights.cpp` (MIT).

use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::time::Duration;

use eden_math::v3::{add, dot, length, scale, sub};

use super::emission::TextureSample;
use super::{
    DRAW_DISTANCE, DrawKind, Emitter, Origin, Rgb, View, carried_share, fade, moved, mul, peak,
};
use crate::lerp::{lerp, lerp3};

/// Sightings closer than this are one flame.
const MERGE_DISTANCE: f32 = 80.0;
/// A flame is a light after this many sightings and this long.
const SETTLE_SIGHTINGS: u32 = 10;
const SETTLE_TIME: Duration = Duration::from_secs(1);
/// One that never settled is forgotten after this long unseen.
const UNSETTLED_TIME: Duration = Duration::from_secs(2);
/// A settled one, when it could not be seen,
const FORGET_TIME: Duration = Duration::from_secs(30);
/// or when it could.
const VANISH_TIME: Duration = Duration::from_secs(4);
/// A carried one goes out after this long: its cloud may be without a particle
/// for a moment.
const CARRIED_TIME: Duration = Duration::from_millis(50);
/// The most flames of the map that are watched, first come first served. More
/// than burn within [`DRAW_DISTANCE`] (about 110 at the most crowded place known):
/// one that finds no place gives no light, however near.
///
/// OURS: the source watches 48.
const MAX_WATCHED: usize = 256;
/// The bright texels of a light add up to more than this.
const MIN_BRIGHT_WEIGHT: f32 = 0.2;
/// Dust, mist, smoke and spray are pale: what is not fire has to be clearly
/// coloured to be a light.
const GLOW_SATURATION: f32 = 0.45;
/// A flame follows what gives it as far as it is large itself, within
/// [`MERGE_DISTANCE`] and this: the source makes one light of a model's flames
/// that are as near to each other.
const MAX_FOLLOW: f32 = 400.0;
/// How far one sighting moves what is known of a flame.
const EASE: f32 = 0.1;
/// A fire that a gadget holds or the map scatters and that glows this much is a
/// torch, and as bright as its texture.
const TORCH_GLOW: f32 = 120.0;
/// A carried flame counts for this many times its particles' glow beside a
/// mesh's ([`carried_share`]).
///
/// A torch and a pair of burning daggers look 4.6 to 6.5 times as large and
/// bright beside a glowing axe as the two glows say. Likely because a mesh's
/// area has its far side and what is hidden in it, and a particle is only what
/// faces the eye. 8 is chosen, not measured: orange is hardly seen on ground
/// that the night makes blue.
const FLAME_SEEN: f32 = 8.0;
/// [`super::CARRIED`] of a flame: more than of a mesh, for the same reason.
const CARRIED_FLAME: f32 = 0.6;
/// How large a carried flame counts as: its light reaches four times this far,
/// down to the ground from the hand that holds it, however small it is.
const FLAME_SIZE: f32 = 60.0;
/// Scattered sparks that give less than this share of a torch's light are none:
/// there are hundreds, and each would take a fire's place.
const MIN_SCATTERED: f32 = 0.1;

/// What burns on the map and may move: the same from frame to frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Burner {
    /// Particles: the instance that emits them, and which of its clouds.
    Cloud(usize, usize),
    /// A posed mesh: the instance and which of its parts.
    Part(usize, usize),
}

/// Where a flame is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlameSource {
    /// Its place.
    pub position: [f32; 3],
    /// Half its extent.
    pub size: f32,
    /// How far below [`Self::position`] the middle of a mesh lies.
    pub to_middle: f32,
    /// It is made of particles, not a mesh.
    pub particles: bool,
    /// On a character's own body or equipment: a number that stays the same
    /// while it burns. `None` for the map's. A spell's effect is neither.
    pub carried: Option<u64>,
    /// What it is of the map; `None`: known by its place alone.
    pub burner: Option<Burner>,
    /// How much of its texture's light it gives, `0..=1`: a carried or a
    /// scattered one with few or faint particles gives less.
    pub share: f32,
    /// A character carries it, no gadget holds it: it lights as a glowing
    /// weapon does.
    pub borne: bool,
}

impl FlameSource {
    /// A mesh of the map with the bounds `low..high`: it burns a quarter of
    /// its height under its top (Z points down).
    #[must_use]
    pub fn mesh(low: [f32; 3], high: [f32; 3]) -> Self {
        let [x, y, middle] = scale(add(low, high), 0.5);
        let ([_, _, top], [_, _, bottom]) = (low, high);
        let quarter = (bottom - top) * 0.25;
        Self {
            position: [x, y, middle - quarter],
            size: 0.5 * length(sub(high, low)),
            to_middle: quarter,
            particles: false,
            carried: None,
            burner: None,
            share: 1.0,
            borne: false,
        }
    }

    /// Particles of the map with the bounds `low..high`.
    #[must_use]
    pub fn particles(low: [f32; 3], high: [f32; 3]) -> Self {
        Self {
            position: scale(add(low, high), 0.5),
            size: 0.5 * length(sub(high, low)),
            to_middle: 0.0,
            particles: true,
            carried: None,
            burner: None,
            share: 1.0,
            borne: false,
        }
    }

    /// The fire `key` on a character, with the bounds `low..high`; its
    /// particles glow `glow` in all ([`FlameDraw::particle_glow`]).
    ///
    /// OURS: the source gives a few sparks, and the small flames of a torch,
    /// the light of a camp fire. Here flames light by what is seen of them, as
    /// the glowing meshes of a weapon do.
    #[must_use]
    pub fn carried(low: [f32; 3], high: [f32; 3], key: u64, glow: f32) -> Self {
        Self {
            size: FLAME_SIZE,
            carried: Some(key),
            share: carried_share(FLAME_SEEN * glow),
            borne: true,
            ..Self::particles(low, high)
        }
    }

    /// The fire `key` that a gadget holds, as [`Self::carried`].
    ///
    /// OURS: the source gives a few sparks the light of a torch.
    #[must_use]
    pub fn held(low: [f32; 3], high: [f32; 3], key: u64, glow: f32) -> Self {
        Self {
            carried: Some(key),
            ..Self::measured(low, high, glow)
        }
    }

    /// Particles that the map scatters, as [`Self::held`]; `None`: too
    /// faint to be a light.
    ///
    /// OURS: as there.
    #[must_use]
    pub fn scattered(low: [f32; 3], high: [f32; 3], glow: f32) -> Option<Self> {
        Some(Self::measured(low, high, glow)).filter(|source| source.share >= MIN_SCATTERED)
    }

    /// Particles with the bounds `low..high` that glow `glow` in all: beside a
    /// torch's, that is their light and their area.
    fn measured(low: [f32; 3], high: [f32; 3], glow: f32) -> Self {
        let share = (glow / TORCH_GLOW).clamp(0.0, 1.0);
        let whole = Self::particles(low, high);
        Self {
            size: whole.size * share.sqrt(),
            share,
            ..whole
        }
    }

    /// This, given by `burner`.
    #[must_use]
    pub const fn of(self, burner: Burner) -> Self {
        Self {
            burner: Some(burner),
            ..self
        }
    }

    /// Where it burns, drawn as `draw`: a blended glow in its middle.
    #[must_use]
    pub fn place(&self, draw: &FlameDraw) -> [f32; 3] {
        let [x, y, z] = self.position;
        let blended = draw.kind.is_blended_glow();
        [x, y, if blended { z + self.to_middle } else { z }]
    }
}

/// How a flame is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlameDraw {
    /// The draw's state.
    pub kind: DrawKind,
    /// Its triangles.
    pub triangles: usize,
    /// Its texture's sample, by [`DrawKind::uses_alpha`].
    pub sample: TextureSample,
    /// The texture factor's alpha.
    pub factor_alpha: u8,
}

/// The light in a texture.
struct Shine {
    colour: Rgb,
    strength: f32,
    warm: bool,
}

/// Whether `colour` is fire's.
fn is_warm([r, g, b]: Rgb) -> bool {
    r > 0.12 && g > r * 0.16 && r > g * 1.08 && g > b * 1.25
}

impl FlameDraw {
    /// Whether it is drawn as flames and glows are and its texture shines. It
    /// says nothing of the triangles; what is no light by this never is one.
    #[must_use]
    pub fn gives_light(&self) -> bool {
        self.kind.may_shine() && self.shine().is_some()
    }

    /// [`Self::gives_light`] for a mesh of the map: an additive one that is no
    /// fire is a glowing part ([`super::Lights::see_glow`]), not a flame.
    #[must_use]
    pub fn mesh_gives_light(&self) -> bool {
        self.gives_light() && (self.is_fire() || self.kind.is_blended_glow())
    }

    /// Whether what it gives off is fire's light, not a coloured glow's.
    #[must_use]
    pub fn is_fire(&self) -> bool {
        self.shine().is_some_and(|shine| shine.warm)
    }

    /// How much a particle `size` large glows whose texture is tinted by
    /// `tint` and faded by `alpha`: its area times the mean light of what is
    /// drawn there.
    #[must_use]
    pub fn particle_glow(&self, size: f32, tint: [u8; 3], alpha: u8) -> f32 {
        let tint = tint.map(|c| f32::from(c) / 255.0);
        let alpha = if self.kind.fades_by_alpha() {
            f32::from(alpha) / 255.0
        } else {
            1.0
        };
        size * size * peak(mul(self.sample.mean, tint)) * alpha
    }

    /// The light its texture gives off, if it does.
    fn shine(&self) -> Option<Shine> {
        if self.sample.bright_weight <= MIN_BRIGHT_WEIGHT {
            return None;
        }
        let bright = self.sample.bright;
        let top = peak(bright);
        if top <= 0.0 {
            return None;
        }
        let blended = self.kind.is_blended_glow();
        let warm = is_warm(bright);
        let lowest = bright.into_iter().fold(top, f32::min);
        if (!warm || blended) && top - lowest < GLOW_SATURATION * top {
            return None;
        }
        // A blended glow fades by the texture factor's alpha.
        let fade = if blended {
            f32::from(self.factor_alpha) / 255.0
        } else {
            1.0
        };
        Some(Shine {
            colour: scale(bright, 1.0 / top),
            strength: self.sample.lit_strength * fade,
            warm,
        })
    }
}

/// What is known of one flame.
#[derive(Clone, Copy, Debug)]
struct Flame {
    position: [f32; 3],
    colour: Rgb,
    size: f32,
    strength: f32,
    last_seen: Duration,
    /// How far its light is in, `0..=1`.
    level: f32,
    /// [`FlameSource::borne`].
    borne: bool,
}

impl Flame {
    fn new(source: &FlameSource, shine: &Shine, now: Duration) -> Self {
        Self {
            position: source.position,
            colour: shine.colour,
            size: source.size,
            strength: shine.strength,
            last_seen: now,
            level: 0.0,
            borne: source.borne,
        }
    }

    /// Seen again. Particles spread and fade, so nothing jumps to what was
    /// seen.
    fn ease(&mut self, source: &FlameSource, shine: &Shine, now: Duration) {
        self.colour = lerp3(self.colour, shine.colour, EASE);
        self.size = lerp(self.size, source.size, EASE);
        self.strength = lerp(self.strength, shine.strength, EASE);
        self.last_seen = now;
    }
}

/// A flame of the map.
#[derive(Clone, Copy, Debug)]
struct Watched {
    flame: Flame,
    first_seen: Duration,
    sightings: u32,
    /// What gives it had settled where it burnt before.
    proven: bool,
    /// Where a fire is in its flicker; a coloured glow has none.
    flicker: Option<f32>,
    /// No particles were seen here: those out of the picture are not shown,
    /// so a hidden mesh beside them says nothing of them.
    mesh: bool,
    /// Its mesh is hidden, or what gave it burns elsewhere now, and nothing
    /// else burns here.
    hidden: bool,
    /// What gives it; one of them, if more burn here.
    burner: Option<Burner>,
}

impl Watched {
    /// Whether `position` is this flame's.
    fn is_at(&self, position: [f32; 3]) -> bool {
        let apart = sub(self.flame.position, position);
        dot(apart, apart) <= MERGE_DISTANCE * MERGE_DISTANCE
    }

    /// Whether what gives this flame is so near at `position` that the flame
    /// moves there.
    fn follows(&self, position: [f32; 3]) -> bool {
        let reach = self.flame.size.clamp(MERGE_DISTANCE, MAX_FOLLOW);
        length(sub(self.flame.position, position)) <= reach
    }

    fn settled(&self) -> bool {
        self.proven || self.stayed()
    }

    /// It has burnt here long enough to be a light.
    fn stayed(&self) -> bool {
        self.sightings >= SETTLE_SIGHTINGS
            && self.flame.last_seen.saturating_sub(self.first_seen) >= SETTLE_TIME
    }

    fn gone(&self, view: &View, now: Duration) -> bool {
        let unseen = now.saturating_sub(self.flame.last_seen);
        if !self.settled() {
            return unseen > UNSETTLED_TIME;
        }
        unseen > FORGET_TIME || (unseen > VANISH_TIME && view.shows(self.flame.position))
    }
}

/// The flames that are known.
#[derive(Clone, Debug, Default)]
pub(super) struct Flames {
    watched: Vec<Watched>,
    carried: BTreeMap<u64, Flame>,
    /// Which of `watched` was seen last. They are shown in one order, so the
    /// search for the next starts here.
    last: usize,
    /// The time of the last frame.
    now: Duration,
}

impl Flames {
    /// Forgets all.
    pub(super) fn clear(&mut self) {
        self.watched.clear();
        self.carried.clear();
    }

    /// A new frame: the lights come and go, and those that are out are
    /// forgotten.
    ///
    /// OURS: the source's come and go at once.
    pub(super) fn forget(&mut self, view: &View, now: Duration) {
        let last = std::mem::replace(&mut self.now, now);
        let passed = now.saturating_sub(last);
        self.watched.retain_mut(|known| {
            let gone = known.gone(view, now);
            let burns = known.settled() && !gone && !known.hidden;
            known.flame.level = moved(known.flame.level, burns, passed);
            !gone || known.flame.level > 0.0
        });
        self.carried.retain(|_, flame| {
            // By the last frame, so a long one puts no torch out.
            let gone = last.saturating_sub(flame.last_seen) > CARRIED_TIME;
            flame.level = moved(flame.level, !gone, passed);
            !gone || flame.level > 0.0
        });
    }

    /// How many of the map's flames are lights.
    pub(super) fn settled(&self) -> usize {
        self.watched.iter().filter(|flame| flame.settled()).count()
    }

    /// One draw, seen from `eye`.
    pub(super) fn see(
        &mut self,
        draw: &FlameDraw,
        source: &FlameSource,
        eye: [f32; 3],
        now: Duration,
    ) {
        let blended = draw.kind.is_blended_glow();
        if draw.triangles < 2 || !draw.kind.may_shine() {
            return;
        }
        let Some(mut shine) = draw.shine() else {
            return;
        };
        shine.strength *= source.share;
        // The other glows on a character are its effects', the additive
        // meshes the glowing parts'.
        let taken = if source.carried.is_some() {
            shine.warm && !blended
        } else {
            shine.warm || source.particles || blended
        };
        if !taken {
            return;
        }
        let source = FlameSource {
            position: source.place(draw),
            ..*source
        };
        let to_eye = sub(source.position, eye);
        if dot(to_eye, to_eye) > DRAW_DISTANCE * DRAW_DISTANCE {
            return;
        }
        let Some(key) = source.carried else {
            self.watch(&source, &shine, now);
            return;
        };
        self.carried
            .entry(key)
            .and_modify(|flame| {
                flame.position = source.position;
                flame.ease(&source, &shine, now);
            })
            .or_insert_with(|| Flame::new(&source, &shine, now));
    }

    /// The mesh of the map drawn as `draw` at `source` is hidden: its light
    /// goes out, unless something else is seen to burn there after this.
    ///
    /// OURS: the source's burns on, as one that is out of the picture does.
    pub(super) fn hide(&mut self, draw: &FlameDraw, source: &FlameSource) {
        let place = source.place(draw);
        let own = source.burner.and_then(|burner| self.of(burner));
        let here = own.or_else(|| self.find(|known| known.is_at(place)));
        let known = here.and_then(|i| self.watched.get_mut(i));
        if let Some(known) = known.filter(|known| known.mesh) {
            known.hidden = true;
        }
    }

    /// The flame that `is_it`; the search starts at the last one seen.
    fn find(&self, is_it: impl Fn(&Watched) -> bool) -> Option<usize> {
        let known = self.watched.len();
        let last = self.last.min(known);
        (last..known)
            .chain(0..last)
            .find(|&i| self.watched.get(i).is_some_and(&is_it))
    }

    /// The flame that `burner` gives.
    fn of(&self, burner: Burner) -> Option<usize> {
        self.find(|known| known.burner == Some(burner))
    }

    /// One sighting of a flame of the map.
    ///
    /// OURS: the source knows a flame by its place alone, so one whose
    /// particles wander is several at once. Here what burns has one: it moves
    /// along, or where it would have to go far, goes out while another comes on
    /// there: at once if this one had stayed, else once that one does.
    fn watch(&mut self, source: &FlameSource, shine: &Shine, now: Duration) {
        let mut proven = false;
        let mut here = source.burner.and_then(|burner| self.of(burner));
        if let Some(own) = here.and_then(|i| self.watched.get_mut(i))
            && !own.follows(source.position)
        {
            proven = own.stayed();
            own.burner = None;
            own.hidden = true;
            here = None;
        }
        let here = here.or_else(|| self.find(|known| known.is_at(source.position)));
        if let Some((i, known)) = here.and_then(|i| Some((i, self.watched.get_mut(i)?))) {
            self.last = i;
            known.mesh &= !source.particles;
            known.hidden = false;
            known.burner = known.burner.or(source.burner);
            known.flame.position = lerp3(known.flame.position, source.position, EASE);
            known.flame.ease(source, shine, now);
            known.sightings = known.sightings.saturating_add(1);
        } else if self.watched.len() < MAX_WATCHED {
            let [x, y, _] = source.position;
            self.watched.push(Watched {
                flame: Flame::new(source, shine, now),
                first_seen: now,
                sightings: 1,
                proven,
                flicker: shine.warm.then(|| (x * 0.0137 + y * 0.0071).abs() % TAU),
                mesh: !source.particles,
                hidden: false,
                burner: source.burner,
            });
        }
    }

    /// The flames that light the scene around `eye`, the map's first.
    pub(super) fn emitters(&self, eye: [f32; 3]) -> Vec<Emitter> {
        let of_the_map = self.watched.iter().filter_map(|known| {
            let flame = &known.flame;
            let distance = length(sub(flame.position, eye));
            (flame.level > 0.0 && distance < DRAW_DISTANCE).then(|| Emitter {
                position: flame.position,
                size: flame.size,
                colour: flame.colour,
                strength: flame.strength * flame.level * fade(distance),
                fixed: true,
                attached: false,
                level: flame.level,
                flicker: known.flicker,
                narrow: false,
                others: false,
                worn: false,
                origin: known.burner.map_or(Origin::Place, Origin::Burner),
            })
        });
        let alight = self.carried.iter().filter(|(_, flame)| flame.level > 0.0);
        let carried = alight.map(|(key, flame)| {
            let level = flame.level * if flame.borne { CARRIED_FLAME } else { 1.0 };
            Emitter {
                position: flame.position,
                size: flame.size,
                colour: flame.colour,
                strength: flame.strength * level * fade(length(sub(flame.position, eye))),
                fixed: false,
                attached: true,
                level,
                flicker: Some(f32::from(u16::try_from(key % 628).unwrap_or(0)) * 0.01),
                narrow: flame.borne,
                others: false,
                worn: false,
                origin: Origin::Carried(*key),
            }
        });
        of_the_map.chain(carried).collect()
    }
}
