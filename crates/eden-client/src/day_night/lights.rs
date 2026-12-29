//! Which things give light, and the point lights they make.
//!
//! The caller shows [`Lights`] what is drawn, once a frame, as plain data: how
//! it is drawn ([`DrawKind`]), what its texture gives off ([`Emission`],
//! measured once) and where it is. [`Lights::collect`] answers with the lights
//! that matter most around the character.
//!
//! | shown with | what | light |
//! |---|---|---|
//! | [`Lights::see_flame`] | particles and warm or coloured glows of the map | once it has stayed in one place for a second |
//! | | fire on a character's body or equipment | at once |
//! | [`Lights::see_effect`] | additive parts of a spell | one for each effect |
//! | [`Lights::see_sparks`] | additive particles of a spell or a firework | one for each effect |
//! | [`Lights::see_glow`] | additive parts of a map model, a character, a weapon | one for each part |
//!
//! Every place is in the game's coordinates, Z down. No clock is read here:
//! the time comes from the caller, so a frozen world freezes the flicker.
//!
//! Source: GWToolbox++ `Windows/GwForever/Lights.{h,cpp}` (MIT), and the files
//! named in the parts below.

mod effects;
mod emission;
mod flames;
mod sparks;

pub use effects::{EffectPart, FactorUse, GLOW_CURVE, REACH_CURVE};
pub use emission::{Emission, Texels, TextureSample};
pub use flames::{Burner, FlameDraw, FlameSource};
pub use sparks::Sparks;

use std::collections::BTreeMap;
use std::time::Duration;

use eden_assets::material::BlendFactor;
use eden_assets::model::MeshDesc;
use eden_math::v3::{cross, dot, length, normalize, sub};

use super::state::DayState;
use crate::lerp::{lerp, lerp3};
use crate::map_content::geometry::PartDrawState;

/// Red, green, blue.
type Rgb = [f32; 3];

/// The most lights there can be at once.
pub const MAX_LIGHTS: usize = 32;

/// What is farther than this from the eye gives no light.
const DRAW_DISTANCE: f32 = 2400.0;
/// [`LightSettings::reach`] that changes no radius.
const REFERENCE_REACH: f32 = 360.0;
/// A light reaches this many times its size, within the limits.
const RADIUS_PER_SIZE: f32 = 4.0;
const MIN_RADIUS: f32 = 60.0;
const MAX_RADIUS: f32 = 1000.0;
/// This much of the light of what a character carries is a light of the list,
/// so a glowing weapon does not light the ground like a lamp; what glows of it
/// on the screen lights by the rest. What it wears has all of its light there,
/// up to [`WORN_MOST`].
///
/// OURS: in the source both have their whole light.
const CARRIED: f32 = 0.4;
/// The strongest a light of what a character wears is, whatever its dye: half
/// of white gloves' own, so they light the snow at their feet and are no lamp.
/// OURS, by eye.
const WORN_MOST: f32 = 0.29;
/// What a character carries is as bright as its texture if it glows this much:
/// its area times the mean light of its texture. A sheen shows itself more than
/// it lights what is around it, so this is far above the glow of a fire that
/// stands.
pub const SHEEN_GLOW: f32 = 1200.0;
/// Brightness of a light of strength 1.
const GAIN: f32 = 1.8;
/// [`PointLight::wrap`] of a light in the open.
const OPEN_WRAP: f32 = 0.4;
/// And of one on a body, which should barely pick out the model's flat
/// triangles. So is a burst of sparks: over 1, nothing is lit as if it were
/// nearer than the size of what burns (`point_light.glsl`).
const ATTACHED_WRAP: f32 = 2.0;
/// Lights are ranked by what they throw on the ground this far around the
/// character.
const SURROUND_REACH: f32 = 600.0;
/// And, where that is nothing, by how near the eye they are.
const FAR_TIE_BREAK: f32 = 0.001;
/// Parts of one glowing thing overlap by this share of the larger one;
/// separate lamps do not.
const MERGE_OVERLAP: f32 = 0.5;
/// One this strong beside the other joins it whole; a fainter one less, so a
/// glow that pulses changes the other by and by.
const FULL_JOIN: f32 = 0.25;
/// From here on the place of two moves from the stronger one's to their middle.
const EVEN_JOIN: f32 = 0.5;
/// A glowing part of the map gives off at least this much.
const MIN_GLOW: f32 = 0.04;
/// A glow or an effect fainter than this cannot be seen.
const MIN_STRENGTH: f32 = 0.005;
/// A part of an effect that is no longer shown goes out over this time.
const END_TIME: Duration = Duration::from_millis(200);
/// A light comes and goes over this time.
const FADE_TIME: Duration = Duration::from_millis(200);
/// One fainter than this takes the place of the light on the screen only in
/// part ([`PointLight::share`]).
const FULL_SHARE: f32 = 0.1;
/// At the limit a light that is in stays until another matters this much more.
const STAY: f32 = 1.1;
/// A light not farther than this from one of the last frame is the same.
const SAME_LIGHT: f32 = 100.0;
/// The most lights that are followed from frame to frame, those that matter
/// most: enough beyond [`MAX_LIGHTS`] that one is out before it is let go.
const MAX_RANKED: usize = 48;
/// The most parts of effects looked at in one frame.
const MAX_EFFECT_PARTS: usize = 256;

/// How much of a light `distance` from the eye is left: it goes out over the
/// last fifth of [`DRAW_DISTANCE`], so none jumps on as the eye comes near.
fn fade(distance: f32) -> f32 {
    let far = (distance - DRAW_DISTANCE * 0.8) / (DRAW_DISTANCE * 0.2);
    1.0 - far.clamp(0.0, 1.0)
}

/// `level` of a light that comes, or goes, once `passed` is over.
fn moved(level: f32, comes: bool, passed: Duration) -> f32 {
    let step = passed.as_secs_f32() / FADE_TIME.as_secs_f32();
    (level + if comes { step } else { -step }).clamp(0.0, 1.0)
}

/// The share of its texture's light that a carried thing gives which glows
/// `glow` ([`SHEEN_GLOW`]), flames and meshes alike.
#[must_use]
pub fn carried_share(glow: f32) -> f32 {
    (glow / SHEEN_GLOW).clamp(0.0, 1.0).powf(GLOW_CURVE)
}

/// The largest channel.
fn peak(colour: Rgb) -> f32 {
    colour.into_iter().fold(0.0, f32::max)
}

/// Channel by channel.
fn mul([ar, ag, ab]: Rgb, [br, bg, bb]: Rgb) -> Rgb {
    [ar * br, ag * bg, ab * bb]
}

/// What the player can set about the lights.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, not a mode"
)]
pub struct LightSettings {
    /// Fires and glows give light.
    pub enabled: bool,
    /// Brightness.
    pub intensity: f32,
    /// How far a light reaches, 360 being four times its own size.
    pub reach: f32,
    /// Fire flickers.
    pub flicker: bool,
    /// The most lights at once, `1..=`[`MAX_LIGHTS`].
    pub count: usize,
    /// Glowing effects give light.
    pub effects: bool,
    /// Glowing equipment and objects do.
    pub glowing: bool,
    /// How strong the highlights on shiny parts are.
    pub highlights: f32,
    /// OURS: what the picture shows casts shadows in their light.
    pub shadows: bool,
}

impl Default for LightSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            intensity: 2.5,
            reach: 360.0,
            flicker: true,
            count: 16,
            effects: true,
            glowing: true,
            highlights: 1.0,
            shadows: false,
        }
    }
}

/// The colour times the brightness of the highlight that the sun, or the moon
/// at night, leaves on a shiny part; black on a map without a day.
///
/// Source: GWToolbox++ `Windows/GwForever/Shaders/finish_ps.hlsl` (MIT).
#[must_use]
pub fn sun_highlight(state: &DayState) -> [f32; 3] {
    let night = state.night.clamp(0.0, 1.0);
    let sun = state.light_share * (1.0 - night);
    let moon = (2.0 * state.moon_gain).clamp(0.0, 1.0);
    let [red, green, blue] = [[1.0, 0.55], [0.95, 0.72], [0.85, 1.0]]
        .map(|[by_day, by_night]| lerp(by_day * sun, by_night * moon, night));
    [red, green, blue]
}

/// How a thing is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawKind {
    /// The source and the destination factor; `None` draws unblended.
    pub blend: Option<(BlendFactor, BlendFactor)>,
    /// It writes depth.
    pub depth_write: bool,
    /// It has an alpha test.
    pub alpha_test: bool,
    /// Bones place its vertices, as those of a plant that sways.
    pub bones: bool,
}

impl DrawKind {
    /// A particle cloud's.
    #[must_use]
    pub fn of(state: PartDrawState, alpha_test: bool) -> Self {
        let factors = |(source, destination)| {
            BlendFactor::from_d3d(source).zip(BlendFactor::from_d3d(destination))
        };
        Self {
            blend: state.blend.and_then(factors),
            depth_write: state.depth_write,
            alpha_test,
            bones: false,
        }
    }

    /// A model part's, with the vertices `desc` describes. The client places
    /// them by bones exactly when each names its group.
    #[must_use]
    pub fn of_mesh(desc: &MeshDesc, state: PartDrawState, alpha_test: bool) -> Self {
        Self {
            bones: desc.group_offset.is_some(),
            ..Self::of(state, alpha_test)
        }
    }

    /// It adds to what is behind it.
    #[must_use]
    pub const fn adds(self) -> bool {
        matches!(self.blend, Some((_, BlendFactor::One)))
    }

    /// The texture's alpha decides how much of it is drawn; else the alpha
    /// may be a gloss mask.
    #[must_use]
    pub const fn uses_alpha(self) -> bool {
        self.alpha_test || self.fades_by_alpha()
    }

    /// The alpha scales what is drawn.
    #[must_use]
    pub const fn fades_by_alpha(self) -> bool {
        matches!(self.blend, Some((BlendFactor::SrcAlpha, _)))
    }

    /// Drawn as flames and glows are.
    #[must_use]
    pub const fn may_shine(self) -> bool {
        self.is_blended_glow() || self.is_additive_particle()
    }

    /// Drawn as flames are.
    const fn is_additive_particle(self) -> bool {
        use BlendFactor::{InvSrcColour, One, SrcAlpha};
        !self.depth_write && matches!(self.blend, Some((One | SrcAlpha, One | InvSrcColour)))
    }

    /// Drawn as the sparkle of a portal is, and as smoke is. Not by bones: the
    /// source passes such a draw over (`HasClipTransform`), and with it a sea
    /// plant with a bright texture.
    const fn is_blended_glow(self) -> bool {
        use BlendFactor::{InvSrcAlpha, SrcAlpha};
        !self.depth_write && !self.bones && matches!(self.blend, Some((SrcAlpha, InvSrcAlpha)))
    }
}

/// What the camera sees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    eye: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
    ahead: [f32; 3],
    scale_x: f32,
    scale_y: f32,
}

impl View {
    /// From `eye` to `focus`, `fov_y` radians high and `aspect` times as
    /// wide; `None` for a camera that looks straight up or down, or nowhere.
    #[must_use]
    pub fn new(eye: [f32; 3], focus: [f32; 3], fov_y: f32, aspect: f32) -> Option<Self> {
        let ahead = normalize(sub(focus, eye));
        let right = normalize(cross([0.0, 0.0, -1.0], ahead));
        if !(dot(right, right) > 0.0 && fov_y > 0.0 && aspect > 0.0) {
            return None;
        }
        let scale_y = 1.0 / (fov_y * 0.5).tan();
        Some(Self {
            eye,
            right,
            up: cross(ahead, right),
            ahead,
            scale_x: scale_y / aspect,
            scale_y,
        })
    }

    /// Whether what burns at `source` can be near enough to be a light.
    #[must_use]
    pub fn reaches(&self, source: &FlameSource) -> bool {
        length(sub(source.position, self.eye)) <= DRAW_DISTANCE + source.to_middle.abs()
    }

    /// Whether what glows at `position` is near enough to be a light.
    #[must_use]
    pub fn near(&self, position: [f32; 3]) -> bool {
        length(sub(position, self.eye)) <= DRAW_DISTANCE
    }

    /// Whether `position` is in the picture and near enough to be a light.
    fn shows(&self, position: [f32; 3]) -> bool {
        let to = sub(position, self.eye);
        let depth = dot(to, self.ahead);
        depth > 1.0
            && depth < DRAW_DISTANCE
            && (dot(to, self.right) * self.scale_x).abs() < depth
            && (dot(to, self.up) * self.scale_y).abs() < depth
    }
}

/// Who carries or wears what glows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bearer {
    /// Nobody: it stands there.
    #[default]
    Nobody,
    /// The player's character.
    Player,
    /// Another one. Its lights get only the places all others leave.
    Other,
}

/// One glowing part as it is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    /// A number that stays the same while it is shown; the map's and the
    /// others count for themselves.
    pub key: u64,
    /// The middle of its mesh.
    pub position: [f32; 3],
    /// Half its extent.
    pub size: f32,
    /// Its texture's sample.
    pub sample: TextureSample,
    /// It belongs to the map and stays where it is.
    pub fixed: bool,
    /// Who has it. What is carried lights less ([`CARRIED`]) and most of that
    /// near itself ([`PointLight::narrow`]).
    pub bearer: Bearer,
    /// It is all that glows of what a character wears. It keeps its
    /// light up to [`WORN_MOST`], near itself for the most part, and is no
    /// part of another's.
    pub worn: bool,
}

/// What gives a light, by the number it was shown under.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Origin {
    /// A flame of the map that is known by its place alone.
    #[default]
    Place,
    /// Another flame of the map.
    Burner(Burner),
    /// A fire on a character: [`FlameSource::carried`].
    Carried(u64),
    /// A glowing part: [`Glow::key`], the map's own if the light is
    /// [`PointLight::fixed`].
    Glow(u64),
    /// An effect: [`EffectPart::effect`].
    Effect(u64),
    /// An effect's sparks, by its number.
    Sparks(u64),
}

/// A light of the last frame, for a report.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnownLight {
    /// What gives it; of several that are one light, the strongest.
    pub origin: Origin,
    /// It burns as fire does.
    pub flickers: bool,
    /// It is drawn: as [`Lights::collect`] gave it.
    pub drawn: bool,
    /// The light.
    pub light: PointLight,
}

/// Anything that gives light, whatever it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "facts of a light, no states of one thing"
)]
struct Emitter {
    position: [f32; 3],
    size: f32,
    colour: Rgb,
    strength: f32,
    fixed: bool,
    attached: bool,
    /// How far it is in, `0..=1`; its strength has this already.
    level: f32,
    /// Where its flicker stands at second 0; `None` for a steady light.
    flicker: Option<f32>,
    /// [`PointLight::narrow`].
    narrow: bool,
    /// It is [`Bearer::Other`]'s.
    others: bool,
    /// [`Glow::worn`].
    worn: bool,
    /// What gives it.
    origin: Origin,
}

/// One light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointLight {
    /// Its place.
    pub position: [f32; 3],
    /// It is dark from here on.
    pub radius: f32,
    /// Its hue, the largest channel 1.
    pub colour: [f32; 3],
    /// Its brightness.
    pub gain: f32,
    /// How far around a surface it lights: 0 is only what faces it.
    pub wrap: f32,
    /// It stays where it is, so a shadow drawn for it can be kept.
    pub fixed: bool,
    /// How far it is in, `0..=1`; its brightness has this already.
    pub share: f32,
    /// How large what gives it is.
    pub size: f32,
    /// Most of it stays near what gives it: an effect's, a carried glow's.
    pub narrow: bool,
}

/// A light of the last frame.
#[derive(Clone, Copy, Debug)]
struct Listed {
    position: [f32; 3],
    /// It was among the lights that matter most.
    chosen: bool,
    /// How far it was in for that.
    level: f32,
}

/// Whether another character carries or wears what gives a light, how much the
/// light matters, and the light.
type Ranked = (bool, f32, PointLight);

/// Those that matter more first, what others carry or wear after the rest.
///
/// OURS: the source has one order. In a town a crowd with glowing weapons
/// stands nearer than any lamp or portal, and those would go out.
fn by_rank(a: &Ranked, b: &Ranked) -> std::cmp::Ordering {
    a.0.cmp(&b.0).then(b.1.total_cmp(&a.1))
}

/// The things that give light, and what is remembered of them.
#[derive(Clone, Debug, Default)]
pub struct Lights {
    settings: LightSettings,
    /// `None`: nothing gives light.
    view: Option<View>,
    now: Duration,
    /// Since the last frame.
    passed: Duration,
    /// Brightness of every light at this hour.
    level: f32,
    map_id: u32,
    flames: flames::Flames,
    /// The parts of effects, by effect and part, and when each was shown last.
    parts: BTreeMap<(u64, usize), (EffectPart, Duration)>,
    /// The sparks of effects.
    bursts: sparks::Bursts,
    /// The glowing parts, by whose they are (the map's first) and key, and
    /// whether each was shown this frame. Their strength is without their
    /// level.
    glows: BTreeMap<(bool, u64), (Emitter, bool)>,
    /// What is shown for the first time is in at once: the map is new, or the
    /// time stands.
    at_once: bool,
    /// The lights of the last frame, chosen or not, and its time.
    listed: (Vec<Listed>, Duration),
    /// The character of the last frame ([`Self::collect`]).
    focus: Option<[f32; 3]>,
}

impl Lights {
    /// A new frame: `day` is the state of the day, `now` the time since any
    /// fixed moment. Then show it what is drawn.
    pub fn begin(
        &mut self,
        settings: &LightSettings,
        day: &DayState,
        view: Option<View>,
        now: Duration,
    ) {
        let passed = now.saturating_sub(self.now);
        self.at_once = self.map_id != day.map_id || passed.is_zero();
        if self.map_id != day.map_id {
            self.glows.clear();
            self.listed.0.clear();
            self.bursts.clear();
        }
        self.passed = passed;
        self.bursts.begin(passed);
        self.glows.retain(|_, (glow, shown)| {
            // In the last frame: this one has shown nothing yet.
            let stays = std::mem::take(shown);
            glow.level = moved(glow.level, stays, passed);
            stays || (glow.level > 0.0 && !passed.is_zero())
        });
        // While the time stands nothing would ever go out.
        if self.map_id != day.map_id || now <= self.now {
            self.parts.clear();
        }
        self.parts
            .retain(|_, (_, shown)| now.saturating_sub(*shown) < END_TIME);
        if self.map_id != day.map_id {
            self.map_id = day.map_id;
            self.flames.clear();
        }
        self.settings = *settings;
        self.view = view.filter(|_| settings.enabled && settings.intensity > 0.0);
        self.now = now;
        self.level = level(day);
        if let Some(view) = &self.view {
            self.flames.forget(view, now);
        }
    }

    /// Particles, or a mesh of the map, drawn this frame. What is no light is
    /// passed over, so any draw may be shown.
    pub fn see_flame(&mut self, draw: &FlameDraw, source: &FlameSource) {
        if let Some(view) = &self.view {
            self.flames.see(draw, source, view.eye, self.now);
        }
    }

    /// A mesh of the map that is hidden in this frame. Say so before what is
    /// drawn is shown: another flame may burn at its place.
    pub fn hide_flame(&mut self, draw: &FlameDraw, source: &FlameSource) {
        self.flames.hide(draw, source);
    }

    /// A part of a spell's effect that adds to the picture
    /// ([`DrawKind::adds`]) and is shown now.
    pub fn see_effect(&mut self, part: EffectPart) {
        if self.view.is_none() || !self.settings.effects {
            return;
        }
        let key = (part.effect, part.part);
        if self.parts.len() >= MAX_EFFECT_PARTS && !self.parts.contains_key(&key) {
            // One that goes out makes room.
            let mut known = self.parts.iter();
            let Some((&out, _)) = known.find(|(_, (_, shown))| *shown < self.now) else {
                return;
            };
            self.parts.remove(&out);
        }
        self.parts.insert(key, (part, self.now));
    }

    /// The sparks of the effect `effect` that add to the picture
    /// ([`DrawKind::adds`]) and are drawn now.
    pub fn see_sparks(&mut self, effect: u64, sparks: &Sparks) {
        if self.view.is_some() && self.settings.effects {
            let passed = (!self.at_once).then_some(self.passed);
            self.bursts.see(effect, sparks, passed);
        }
    }

    /// The parts of effects as they shine now, those that go out with them.
    fn shining(&self) -> impl Iterator<Item = EffectPart> {
        self.parts.values().map(|&(part, shown)| {
            let unseen = self.now.saturating_sub(shown);
            let left = 1.0 - unseen.as_secs_f32() / END_TIME.as_secs_f32();
            EffectPart {
                tint: part.tint.map(|c| c * left.clamp(0.0, 1.0)),
                ..part
            }
        })
    }

    /// A part of the map, of a character or of equipment that adds to the
    /// picture ([`DrawKind::adds`]).
    pub fn see_glow(&mut self, glow: &Glow) {
        let Some(view) = self.view.as_ref().filter(|_| self.settings.glowing) else {
            return;
        };
        let to_eye = sub(glow.position, view.eye);
        let top = peak(glow.sample.mean);
        if dot(to_eye, to_eye) > DRAW_DISTANCE * DRAW_DISTANCE
            || (glow.fixed && glow.sample.lit_strength < MIN_GLOW)
            || top <= 0.0
        {
            return;
        }
        let key = (!glow.fixed, glow.key);
        let most = if glow.worn { WORN_MOST } else { f32::INFINITY };
        let new = if self.at_once { 1.0 } else { 0.0 };
        let level = self.glows.get(&key).map_or(new, |(known, _)| known.level);
        let glow = Emitter {
            position: glow.position,
            size: glow.size,
            colour: glow.sample.mean.map(|v| v / top),
            strength: glow.sample.lit_strength.min(most) * fade(length(to_eye)),
            fixed: glow.fixed,
            attached: !glow.fixed,
            level,
            flicker: None,
            narrow: glow.bearer != Bearer::Nobody,
            others: glow.bearer == Bearer::Other,
            worn: glow.worn,
            origin: Origin::Glow(glow.key),
        };
        self.glows.insert(key, (glow, true));
    }

    /// How many of the map's flames are known.
    #[must_use]
    pub fn fires(&self) -> usize {
        self.flames.settled()
    }

    /// The lights of this frame, the most important first: those that light
    /// most of the ground around `focus`, the character (`None`: the eye).
    #[must_use]
    pub fn collect(&mut self, focus: Option<[f32; 3]>) -> Vec<PointLight> {
        let Some(View { eye, .. }) = self.view else {
            return Vec::new();
        };
        self.focus = focus;
        let emitters = self.emitters(eye);
        let ranked = emitters.iter().map(|e| self.ranked(e, eye)).collect();
        self.choose(ranked)
    }

    /// Every light of the last frame, drawn or not, the drawn ones first and
    /// each by how much it matters.
    #[must_use]
    pub fn known(&self) -> Vec<KnownLight> {
        let Some(View { eye, .. }) = self.view else {
            return Vec::new();
        };
        let emitters = self.emitters(eye).into_iter();
        let mut known: Vec<_> = emitters.map(|e| (self.ranked(&e, eye), e)).collect();
        known.sort_by(|(a, _), (b, _)| by_rank(a, b));
        let row = |((.., light), of): (Ranked, Emitter), level: Option<f32>| KnownLight {
            origin: of.origin,
            flickers: of.flicker.is_some(),
            drawn: level.is_some(),
            light: PointLight {
                gain: light.gain * level.unwrap_or(1.0),
                share: light.share * level.unwrap_or(1.0),
                ..light
            },
        };
        let mut drawn = Vec::new();
        let alight = self.listed.0.iter().filter(|at| at.level > 0.0);
        for at in alight.take(MAX_LIGHTS) {
            // Nothing has changed since: it is there to the bit.
            let here = |light: &PointLight| {
                light.position.map(f32::to_bits) == at.position.map(f32::to_bits)
            };
            let i = known.iter().position(|((.., light), _)| here(light));
            drawn.extend(i.map(|i| row(known.remove(i), Some(at.level))));
        }
        drawn.extend(known.into_iter().map(|left| row(left, None)));
        drawn
    }

    /// Everything that gives light this frame, seen from `eye`.
    fn emitters(&self, eye: [f32; 3]) -> Vec<Emitter> {
        let mut emitters = self.flames.emitters(eye);
        let glows = self.glows.values().map(|&(glow, _)| {
            let carried = glow.narrow && !glow.worn;
            let listed = if carried { CARRIED } else { 1.0 };
            Emitter {
                strength: listed * glow.strength * glow.level,
                level: listed * glow.level,
                ..glow
            }
        });
        // Each kind by itself: a lamp beside a weapon or an effect stays as
        // it is. What two characters wear never becomes one light: that would
        // be half as bright at once as they pass each other.
        let (worn, glows): (Vec<_>, Vec<_>) = glows.partition(|glow| glow.worn);
        let (carried, glows): (Vec<_>, Vec<_>) = glows.into_iter().partition(|glow| glow.narrow);
        let (others, own): (Vec<_>, Vec<_>) = carried.iter().partition(|glow| glow.others);
        let effects = effects::emitters(self.shining(), eye);
        let bursts: Vec<_> = self.bursts.emitters(eye).collect();
        let lit = |light: &Emitter| light.strength >= MIN_STRENGTH;
        let kinds = [glows, own, others, effects, bursts].into_iter();
        let merged = kinds.flat_map(|kind| merge_overlapping(&kind));
        emitters.extend(worn.into_iter().chain(merged).filter(lit));
        emitters
    }

    /// `emitter` as a light seen from `eye`, and how much it matters.
    fn ranked(&self, emitter: &Emitter, eye: [f32; 3]) -> Ranked {
        let mut light = self.light(emitter);
        light.share *= shown(emitter, light.share);
        let matters = importance(&light, self.focus.unwrap_or(eye), eye);
        (emitter.others, matters, light)
    }

    /// Of `ranked`, with how much each matters, the lights the settings allow.
    ///
    /// OURS: in the source two change places at once. Here one that comes or
    /// goes at the limit does so over [`FADE_TIME`], the one that goes beside
    /// the others while there is room ([`MAX_LIGHTS`]).
    fn choose(&mut self, mut ranked: Vec<Ranked>) -> Vec<PointLight> {
        let count = self.settings.count.clamp(1, MAX_LIGHTS);
        ranked.sort_by(by_rank);
        ranked.truncate(MAX_RANKED);
        let (mut known, last) = std::mem::take(&mut self.listed);
        let passed = self.now.saturating_sub(last);
        // The light of the last frame that is nearest, each once.
        let settled = ranked.len() <= count && known.iter().all(|light| light.level >= 1.0);
        let mut before = |light: &PointLight| {
            if settled {
                return None;
            }
            let apart = |at: &Listed| length(sub(at.position, light.position));
            let nearest = known
                .iter()
                .enumerate()
                .map(|(i, at)| (i, apart(at)))
                .filter(|&(_, apart)| apart <= SAME_LIGHT)
                .min_by(|(_, a), (_, b)| a.total_cmp(b));
            nearest.map(|(i, _)| known.swap_remove(i))
        };
        let mut lights: Vec<_> = ranked
            .into_iter()
            .map(|(others, matters, light)| {
                let known = before(&light);
                let stays = known.is_some_and(|known| known.chosen);
                let matters = matters * if stays { STAY } else { 1.0 };
                ((others, matters, light), known)
            })
            .collect();
        lights.sort_by(|(a, _), (b, _)| by_rank(a, b));

        let mut out = Vec::new();
        let mut now = Vec::with_capacity(lights.len());
        for (i, ((.., mut light), known)) in lights.into_iter().enumerate() {
            let chosen = i < count;
            let level = match known {
                Some(known) if !passed.is_zero() => moved(known.level, chosen, passed),
                _ if chosen => 1.0,
                _ => 0.0,
            };
            now.push(Listed {
                position: light.position,
                chosen,
                level,
            });
            if level > 0.0 && out.len() < MAX_LIGHTS {
                light.gain *= level;
                light.share *= level;
                out.push(light);
            }
        }
        self.listed = (now, self.now);
        out
    }

    /// `emitter` as a light.
    fn light(&self, emitter: &Emitter) -> PointLight {
        let settings = &self.settings;
        let flicker = emitter
            .flicker
            .filter(|_| settings.flicker)
            .map_or(1.0, |phase| flicker(self.now, phase));
        let radius = (emitter.size * RADIUS_PER_SIZE).clamp(MIN_RADIUS, MAX_RADIUS);
        PointLight {
            position: emitter.position,
            radius: radius * (settings.reach / REFERENCE_REACH),
            colour: emitter.colour,
            gain: settings.intensity * GAIN * emitter.strength * self.level * flicker,
            wrap: if emitter.attached {
                ATTACHED_WRAP
            } else {
                OPEN_WRAP
            },
            fixed: emitter.fixed,
            share: self
                .view
                .as_ref()
                .map_or(1.0, |view| fade(length(sub(emitter.position, view.eye)))),
            size: emitter.size,
            narrow: emitter.narrow,
        }
    }
}

/// The brightness of every light at the hour of `day`: faint beside daylight,
/// it comes into its own in the dark.
#[must_use]
pub fn level(day: &DayState) -> f32 {
    let warmth = (day.dawn + day.dusk).clamp(0.0, 1.0);
    let scene = 1.0 + 0.7 * day.night + 0.22 * warmth + 0.08 * day.cloud_cover;
    scene * lerp(0.35, 1.0, day.night.clamp(0.0, 1.0))
}

/// How bright a flame is at `now`: 1, give or take .07.
fn flicker(now: Duration, phase: f32) -> f32 {
    let (seconds, phase) = (now.as_secs_f64(), f64::from(phase));
    let slow = super::clock::narrow((9.7 * seconds + phase).sin());
    let quick = super::clock::narrow((17.3 * seconds + 1.7 * phase).sin());
    1.0 + 0.045 * slow + 0.025 * quick
}

/// How far `emitter` is in, beside what the distance leaves of it, `near`: a
/// faint one gives way to the light on the screen by and by.
fn shown(emitter: &Emitter, near: f32) -> f32 {
    let own = if near > 0.0 {
        emitter.strength / near
    } else {
        0.0
    };
    emitter.level * (own / FULL_SHARE).min(1.0)
}

/// What `light` throws on the ground around `focus`.
fn importance(light: &PointLight, focus: [f32; 3], eye: [f32; 3]) -> f32 {
    let to_focus = sub(light.position, focus);
    let reach = light.radius + SURROUND_REACH;
    let ratio = dot(to_focus, to_focus) / (reach * reach);
    let edge = (1.0 - ratio).max(0.0);
    let falloff = edge * edge / (1.0 + 16.0 * ratio);
    let near = FAR_TIE_BREAK / (1.0 + length(sub(light.position, eye)) * 0.001);
    light.gain * peak(light.colour) * (falloff + near)
}

/// The parts of one glowing thing, a portal's surfaces, as one light: the place
/// of the strongest, the size of all, the colour by strength.
///
/// OURS: in the source the faintest part gives the light its size at once, and
/// the place jumps when another part becomes the strongest. Here both move
/// with the parts' strengths ([`FULL_JOIN`], [`EVEN_JOIN`]).
fn merge_overlapping(parts: &[Emitter]) -> Vec<Emitter> {
    let mut merged: Vec<(Emitter, f32)> = Vec::new();
    for part in parts {
        let apart = |light: &Emitter| length(sub(part.position, light.position));
        let owner = merged
            .iter_mut()
            .find(|(light, _)| apart(light) < MERGE_OVERLAP * light.size.max(part.size));
        let Some((light, weight)) = owner else {
            merged.push((*part, part.strength));
            continue;
        };
        let together = apart(light) + f32::midpoint(light.size, part.size);
        let together = light.size.max(part.size).max(together);
        let (strong, weak) = if part.strength > light.strength {
            (*part, *light)
        } else {
            (*light, *part)
        };
        let even = if strong.strength > 0.0 {
            weak.strength / strong.strength
        } else {
            1.0
        };
        let to_middle = 0.5 * ((even - EVEN_JOIN) / (1.0 - EVEN_JOIN)).max(0.0);
        light.size = lerp(strong.size, together, (even / FULL_JOIN).min(1.0));
        light.position = lerp3(strong.position, weak.position, to_middle);
        light.strength = strong.strength;
        light.fixed = strong.fixed;
        light.flicker = strong.flicker;
        light.origin = strong.origin;
        let total = *weight + part.strength;
        if total > 0.0 {
            for (own, added) in light.colour.iter_mut().zip(part.colour) {
                *own = (*own * *weight + added * part.strength) / total;
            }
            light.level = (light.level * *weight + part.level * part.strength) / total;
        }
        *weight = total;
        light.attached |= part.attached;
    }
    merged.into_iter().map(|(light, _)| light).collect()
}

#[cfg(test)]
mod tests;
