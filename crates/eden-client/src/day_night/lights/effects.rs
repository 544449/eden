//! The light of a spell's glowing parts: one light for each effect.
//!
//! Source: GWToolbox++ `Windows/GwForever/EffectLights.cpp` (MIT).

use eden_math::v3::{add, dot, length, scale, sub};

use super::emission::TextureSample;
use super::{DRAW_DISTANCE, DrawKind, Emitter, Origin, Rgb, fade, mul, peak};
use crate::part_stages::{PartArg, PartChannel, PartStage};

/// An effect's parts together are at most this strong.
const MAX_STRENGTH: f32 = 1.5;
/// A part this strong beside the strongest gives the effect its whole radius;
/// a fainter one less, so none changes the reach at once.
const FULL_RADIUS: f32 = 0.25;
/// An effect whose glow fills this share of the disc around it has its whole
/// light, a thinner one less: two narrow rings do not light the ground as a
/// disc of their size would.
const FULL_FILL: f32 = 0.15;
/// This much of the light of an effect, and of its sparks, is a light of the
/// list; what glows of it on the screen lights by the rest.
pub(super) const LISTED: f32 = 0.35;
/// How light falls with the glow that gives it: slower than the glow, so a
/// small one is weak and not gone.
pub const GLOW_CURVE: f32 = 0.75;
/// How the reach falls with that light: far slower, so a small glow still
/// lights the ground a little.
pub const REACH_CURVE: f32 = 0.2;

/// `D3DTOP_SELECTARG1`, `D3DTOP_MODULATE`, `D3DTOP_MODULATE2X`.
const SELECT: u32 = 2;
const MODULATE: u32 = 4;
const MODULATE_2X: u32 = 5;

/// How a part's first stage uses the part's colour, which the client moves
/// over time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FactorUse {
    /// The stage's own scale.
    scale: f32,
    /// The colour tints the texture.
    colour: bool,
    /// Its alpha fades it.
    alpha: bool,
    /// A shader program fades all it draws by the alpha, whatever the blend.
    program: bool,
}

impl FactorUse {
    /// How `stage`, the first, uses it; `None` for a stage no light is taken
    /// from.
    #[must_use]
    pub fn of(stage: &PartStage) -> Option<Self> {
        let scale = match stage.colour.d3d_op {
            SELECT | MODULATE => 1.0,
            MODULATE_2X => 2.0,
            _ => return None,
        };
        let reads = |channel: &PartChannel| {
            [channel.arg1, channel.arg2]
                .iter()
                .any(|arg| arg.source == PartArg::TFactor)
        };
        Some(Self {
            scale,
            colour: reads(&stage.colour),
            alpha: reads(&stage.alpha),
            program: false,
        })
    }

    /// As a shader program takes it that scales by the alpha: the stage's own
    /// scale and colour are not the program's.
    #[must_use]
    pub const fn faded_by_program(self) -> Self {
        Self {
            scale: 1.0,
            colour: false,
            program: true,
            ..self
        }
    }

    /// What `factor` (red, green, blue, alpha) makes of the texture's colour
    /// in a draw of `kind`.
    #[must_use]
    pub fn tint(self, kind: DrawKind, factor: [u8; 4]) -> Rgb {
        let [r, g, b, a] = factor.map(|v| f32::from(v) / 255.0);
        let fade = if self.program || self.alpha && kind.fades_by_alpha() {
            a
        } else {
            1.0
        };
        let colour = if self.colour { [r, g, b] } else { [1.0; 3] };
        scale(colour, self.scale * fade)
    }
}

/// One glowing part of an effect as it is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectPart {
    /// Which effect it belongs to.
    pub effect: u64,
    /// Which of the effect's parts, the same as long as it is shown.
    pub part: usize,
    /// Its texture's sample.
    pub sample: TextureSample,
    /// Its colour now ([`FactorUse::tint`]).
    pub tint: Rgb,
    /// The middle of its bounds.
    pub centre: [f32; 3],
    /// Their radius.
    pub radius: f32,
    /// Its glow, its area times the mean light of its texture, as a share of
    /// the disc of its radius at rest. It stays as the part grows.
    pub fill: f32,
}

/// The parts of one effect, added up.
struct Effect {
    /// [`EffectPart::effect`].
    id: u64,
    weighted_centre: [f32; 3],
    weight: f32,
    /// Of each part, its strength, radius and [`EffectPart::fill`].
    parts: Vec<(f32, f32, f32)>,
    strength: f32,
    emitted: Rgb,
}

impl Effect {
    /// How large it is: as its largest part, of those that count
    /// ([`FULL_RADIUS`]); and the share of its light it gives, by how much of
    /// a disc that large it fills ([`FULL_FILL`]).
    fn size(&self) -> (f32, f32) {
        let strengths = self.parts.iter().map(|&(s, ..)| s);
        let strongest = strengths.fold(0.0, f32::max);
        let counts = |strength: f32| {
            if strongest > 0.0 {
                (strength / (FULL_RADIUS * strongest)).min(1.0)
            } else {
                1.0
            }
        };
        let (mut size, mut glow) = (0.0, 0.0);
        for &(strength, radius, fill) in &self.parts {
            let counts = counts(strength);
            size = f32::max(size, radius * counts);
            glow += fill * radius * radius * counts;
        }
        let whole = FULL_FILL * size * size;
        let share = if glow < whole { glow / whole } else { 1.0 };
        (size, share.powf(GLOW_CURVE))
    }
}

/// One emitter for each effect of `parts` in reach of `eye`, in the order the
/// effects came.
///
/// OURS: the source drops a part by what its texture gives off on average, so
/// one with a dark texture goes out while it still shines. Here a part counts
/// down to nothing. And the source never asks how much of the effect glows
/// ([`FULL_FILL`]).
pub(super) fn emitters(parts: impl IntoIterator<Item = EffectPart>, eye: [f32; 3]) -> Vec<Emitter> {
    let mut effects: Vec<Effect> = Vec::new();
    for part in parts {
        let emitted = mul(part.sample.mean, part.tint);
        let weight = peak(emitted);
        let to_eye = sub(part.centre, eye);
        if weight <= 0.0 || dot(to_eye, to_eye) > DRAW_DISTANCE * DRAW_DISTANCE {
            continue;
        }
        // The moving colour says how strongly the texture shines, its lit
        // share how strong that is.
        let strength = part.sample.lit_strength * peak(part.tint);
        let weighted_centre = scale(part.centre, weight);
        if let Some(sum) = effects.iter_mut().find(|sum| sum.id == part.effect) {
            sum.weighted_centre = add(sum.weighted_centre, weighted_centre);
            sum.weight += weight;
            sum.parts.push((strength, part.radius, part.fill));
            sum.strength += strength;
            sum.emitted = add(sum.emitted, emitted);
        } else {
            effects.push(Effect {
                id: part.effect,
                weighted_centre,
                weight,
                parts: vec![(strength, part.radius, part.fill)],
                strength,
                emitted,
            });
        }
    }
    effects
        .iter()
        .map(|sum| {
            let position = scale(sum.weighted_centre, 1.0 / sum.weight);
            let (size, share) = sum.size();
            Emitter {
                position,
                size: size * share.powf(REACH_CURVE),
                colour: scale(sum.emitted, 1.0 / peak(sum.emitted)),
                strength: LISTED
                    * sum.strength.min(MAX_STRENGTH)
                    * share
                    * fade(length(sub(position, eye))),
                level: LISTED,
                narrow: true,
                origin: Origin::Effect(sum.id),
                ..Emitter::default()
            }
        })
        .collect()
}
