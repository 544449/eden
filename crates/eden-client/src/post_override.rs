//! **the post-process override — the death tint's state**.
//!
//! When the player dies, unless observing, an override is applied over 4 s with
//! the tint `(0.0, {0,0,0}, 0.4)`; on resurrection it reverts over 1 s. The
//! override is a weight `w` that a critically damped spring ([`Spring`])
//! carries to 1 (applied) or 0 (reverted) over the time the call names; each
//! frame the map's tint ([`EnvTint`]) is lerped toward the override's by `w`
//! ([`LiveTint`]). **The spring is stepped twice a frame while the override
//! is live**, so its effective rate is twice `2 / time`.
//!
//! What that tint draws is [`LiveTint::combine`]: with post effects on, a live
//! tint mixes the frame toward its luminance by
//! `saturation = B · 0.98 + 0.008` (0.4 for the dead player at full weight).
//! **With post effects off there is no death tint at all**.
//!
//! A map that authors a colour amount (`A > 0`) takes a colour tint instead
//! ([`Combine::ColourTint`]), which also reads the live colour
//! ([`LiveTint::colour`]): it is the environment's while no override tint is
//! live, else it moves `w` of the way to the override's colour EVERY FRAME
//! (from its own last value, not the environment's: a frame-rate-dependent
//! ease, as the client).
//!
//! The override's own value springs (time 1, stepped once a frame while the
//! override is live) carry the bloom, the motion blur and the tint toward the
//! last call's targets. The first call of each kind since the override went off
//! seeds its value (the bloom's from the environment's, the others' from the
//! call). [`PostOverrideCall`] is cinematic statements 82–86
//! ([`PostOverride::call`]). Its consumers are [`PostOverride::live_bloom`]
//! (the post grey) and [`PostOverride::live_motion_blur`]
//! (`eden_render::motion_blur`) and [`PostOverride::live_distort`]
//! (`eden_render::distort`).
//!
//! Drinking ([`drinking_calls`]) takes the drink kind and `level / 5`. A zero
//! amount reverts the override over 1 s. Otherwise it weights that drink's row
//! of [`DRINK_EFFECTS`] by the amount (squared for every kind but 0) into a
//! motion blur, a tint and a distort, then applies the override over 1 s. It
//! does nothing while the post effects are off. Not ported: rage mode and the
//! dev keys.

#[cfg(test)]
mod tests;

/// The override's spring time at death, seconds.
pub const DEATH_APPLY_S: f32 = 4.0;
/// The override's spring time at resurrection, seconds.
pub const RESURRECT_REVERT_S: f32 = 1.0;
/// The death override's tint B.
pub const DEATH_TINT_B: f32 = 0.4;
/// The death override's tint A (no colour).
pub const DEATH_TINT_A: f32 = 0.0;
/// The death override's tint colour.
pub const DEATH_TINT_COLOUR: [f32; 3] = [0.0; 3];
/// `w` at or below this, with the target 0, is the override off (`1/512`).
const LIVE_EPSILON: f32 = 0.001_953_125;
/// The tint path switches on below this B.
const B_NEUTRAL_BELOW: f32 = 0.98;
/// The desaturation's constant: `x · 0.98 + 0.008`.
const COMBINE_SCALE: f32 = 0.98;
/// See [`COMBINE_SCALE`].
const COMBINE_BIAS: f32 = 0.008;

/// The critically damped spring: `ω = 2 / time`, `x = ω·dt`,
/// `e = 1 / (1 + x + x²/2 + x³/6)`, `t = (vel + ω·(value − target))·dt`,
/// `value = target + (value − target + t)·e`, `vel = (vel − ω·t)·e`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    /// The time the last call named.
    pub time: f32,
    /// The value.
    pub value: f32,
    /// The target.
    pub target: f32,
    /// The velocity.
    pub velocity: f32,
}

impl Spring {
    /// One step of `dt` seconds.
    pub fn advance(&mut self, dt: f32) {
        let omega = 2.0 / self.time;
        let x = dt * omega;
        let change = self.value - self.target;
        let t = (change * omega + self.velocity) * dt;
        let e = 1.0 / (((x * 0.166_666_67 + 0.5) * x + 1.0) * x + 1.0);
        self.value = (t + change) * e + self.target;
        self.velocity = e * (self.velocity - t * omega);
    }
}

/// The map environment's tint `(A, colour, B)`: the effect
/// record's `tint_a` / `tint_b` (`eden_assets::map::sky::EffectRecord`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnvTint {
    /// Colour amount; `0` is neutral.
    pub a: f32,
    /// Saturation term; `1` is neutral.
    pub b: f32,
    /// The colour, RGB `0..=1`: from the record's B, G, R bytes, over 255.
    pub colour: [f32; 3],
}

impl EnvTint {
    /// No tint (`A 0`, `B 1`).
    pub const NEUTRAL: Self = Self {
        a: 0.0,
        b: 1.0,
        colour: [0.0; 3],
    };

    /// From an effect record's `tint_a`, `tint_b` and `tint_colour_bgr`.
    #[must_use]
    pub fn from_record(a: f32, b: f32, bgr: [u8; 3]) -> Self {
        let unit = |v: u8| f32::from(v) / 255.0;
        Self {
            a,
            b,
            colour: [unit(bgr[2]), unit(bgr[1]), unit(bgr[0])],
        }
    }
}

/// The tint this frame draws with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveTint {
    /// Colour amount.
    pub a: f32,
    /// Saturation term.
    pub b: f32,
    /// The colour, RGB.
    pub colour: [f32; 3],
}

/// Which full-frame combine draws the tint (post effects on).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Combine {
    /// No tint (bloom only).
    Plain,
    /// The frame mixed toward its luminance,
    /// `mix(dot(c, (0.2125, 0.7154, 0.0721)), c, saturation)`.
    Desat {
        /// `B · 0.98 + 0.008`; the shader saturates it to `0..=1`.
        saturation: f32,
    },
    /// `A > 0`: the desaturated frame, then a
    /// luminance-weighted multiply / screen by `colour`, mixed in by `a`.
    ColourTint {
        /// The live A.
        amount: f32,
        /// `B · 0.98 + 0.008`, as [`Combine::Desat`].
        saturation: f32,
        /// The live colour.
        colour: [f32; 3],
    },
}

impl LiveTint {
    /// Tinted when `A > 1/512 || B < 0.98`; then `A > 0` gives the colour
    /// tint, else desaturation.
    #[must_use]
    pub fn combine(self) -> Combine {
        let tinted = self.a > LIVE_EPSILON || self.b < B_NEUTRAL_BELOW;
        let saturation = self.b * COMBINE_SCALE + COMBINE_BIAS;
        if !tinted {
            Combine::Plain
        } else if self.a > 0.0 {
            Combine::ColourTint {
                amount: self.a,
                saturation,
                colour: self.colour,
            }
        } else {
            Combine::Desat { saturation }
        }
    }
}

/// The flag word: which override values a call has seeded since the override
/// last went off.
const FLAG_BLOOM: u8 = 1;
/// See [`FLAG_BLOOM`]: the distort.
const FLAG_DISTORT: u8 = 2;
/// See [`FLAG_BLOOM`]: the motion blur.
const FLAG_MOTION_BLUR: u8 = 4;
/// See [`FLAG_BLOOM`]: the tint.
const FLAG_TINT: u8 = 8;
/// The override values' springs' time (`ω = 2`).
const VALUE_SPRING_S: f32 = 1.0;
/// The motion blur base: amount 0, zoom 1.
const MOTION_BLUR_BASE: MotionBlur = MotionBlur {
    amount: 0.0,
    zoom: 1.0,
};

/// How a cinematic palette colour is laid over the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CinematicBlend {
    /// Blended by its alpha.
    Alpha,
    /// Added, scaled by its alpha.
    AddAlpha,
}

/// One cinematic palette entry: a colour stored `B, G, R, A` and its blend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CinematicColour {
    /// The colour's bytes, `B, G, R, A`.
    pub bgra: [u8; 4],
    /// How the fade lays it over the scene.
    pub blend: CinematicBlend,
}

impl CinematicColour {
    /// The colour as `R, G, B, A`.
    #[must_use]
    pub const fn rgba(self) -> [u8; 4] {
        let [b, g, r, a] = self.bgra;
        [r, g, b, a]
    }
}

const fn cine(b: u8, g: u8, r: u8, a: u8, blend: CinematicBlend) -> CinematicColour {
    CinematicColour {
        bgra: [b, g, r, a],
        blend,
    }
}

/// The cinematic palette: the one table both the tint (statement 86's
/// `u8 colour`) and the fade (statement 12) index. An index past the end
/// is no entry (the tint is black, the fade takes its default).
pub const CINEMATIC_PALETTE: [CinematicColour; 10] = {
    use CinematicBlend::{AddAlpha, Alpha};
    [
        cine(0, 0, 0, 255, Alpha),
        cine(0, 24, 3, 140, Alpha),
        cine(0, 0, 0, 85, Alpha),
        cine(40, 140, 255, 35, AddAlpha),
        cine(0, 5, 30, 70, Alpha),
        cine(255, 85, 0, 20, AddAlpha),
        cine(240, 0, 80, 90, AddAlpha),
        cine(94, 38, 18, 255, Alpha),
        cine(255, 255, 255, 240, AddAlpha),
        cine(255, 255, 255, 255, AddAlpha),
    ]
};

/// Statement 86's colour for palette `index`: the entry's bytes 0, 1, 2 / 255,
/// drawn as R, G, B.
#[must_use]
pub fn palette_colour(index: u8) -> [f32; 3] {
    CINEMATIC_PALETTE
        .get(usize::from(index))
        .map_or([0.0; 3], |c| {
            let [x, y, z, _] = c.bgra;
            [x, y, z].map(|v| f32::from(v) / 255.0)
        })
}

/// The motion blur: last frame's picture, zoomed
/// about the centre, blended over this one by `amount`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionBlur {
    /// The history's alpha.
    pub amount: f32,
    /// `b`: the history's texture coordinates scale about the centre by
    /// `2 − b` (`h = (b − 1) / 2`, `uv · (1 − 2h) + h`).
    pub zoom: f32,
}

impl MotionBlur {
    /// Drawn when the amount exceeds 1/512.
    #[must_use]
    pub fn drawn(self) -> Option<Self> {
        (self.amount > LIVE_EPSILON).then_some(self)
    }
}

/// The screen distortion: a 40 × 40 vertex grid whose
/// points move by sines of their distance from the centre and of the two
/// diagonals, `amount · sin(frequency · π · x + phase)`, fading to nothing
/// within a tenth of the screen of each edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Distort {
    /// `w` times the distort's amount (`A`).
    pub amount: f32,
    /// The distort's frequency (`F`, used times π).
    pub frequency: f32,
    /// The phase (`T`): the speed integrated over the frames.
    pub phase: f32,
}

impl Distort {
    /// Drawn only while the bloom (`live_bloom > 1/512`) or the tint
    /// (`tinted`) is drawn; otherwise the frame is copied undistorted.
    #[must_use]
    pub fn drawn(self, live_bloom: f32, tinted: bool) -> Option<Self> {
        (live_bloom > LIVE_EPSILON || tinted).then_some(self)
    }
}

/// Each drink kind's effect, one row per kind: motion blur amount, motion blur
/// zoom, distort amount,
/// distort frequency, distort speed and tint A.
pub const DRINK_EFFECTS: [[f32; 6]; 9] = [
    [0.6, 1.01, 0.015, 3.4, 2.0, 0.75],
    [0.8, 1.02, 0.04, 0.757_6, 1.0, 0.0],
    [0.6, 1.01, 0.01, 2.575_7, 0.5, 1.0],
    [0.6, 1.01, 0.01, 1.757_5, 0.5, 1.0],
    [0.8, 1.02, 0.04, 1.2, 2.0, 1.0],
    [0.9, 1.04, 0.04, 0.757_6, 1.0, 0.0],
    [0.7, 1.04, 0.02, 1.6, 1.0, 0.75],
    [0.6, 1.01, 0.01, 0.757_6, 0.5, 1.0],
    [0.6, 1.01, 0.01, 0.757_6, 0.5, 1.0],
];

/// Each drink kind's tint colour, three bytes, read last first
/// ([`drink_colour`]).
pub const DRINK_COLOURS: [[u8; 3]; 9] = [
    [0x00, 0x5C, 0xFF],
    [0xFF, 0xFF, 0xFF],
    [0x43, 0x95, 0x00],
    [0x78, 0x78, 0xFC],
    [0x1C, 0xF0, 0xF8],
    [0xFF, 0xFF, 0xFF],
    [0x12, 0x5F, 0xED],
    [0x43, 0x95, 0x00],
    [0x78, 0x78, 0xFC],
];

/// Drink kind `drink`'s tint colour as R, G, B: its bytes 2, 1, 0 / 255.
#[must_use]
pub fn drink_colour(drink: usize) -> Option<[f32; 3]> {
    let [b0, b1, b2] = *DRINK_COLOURS.get(drink)?;
    Some([b2, b1, b0].map(|v| f32::from(v) / 255.0))
}

/// The override's spring time for a drink, applied and reverted (`1.0`).
pub const DRINK_SPRING_S: f32 = 1.0;

/// The calls for drink kind `drink` at `amount` (`level / 5`). A zero amount is
/// [`PostOverrideCall::Revert`]; else the motion blur, tint and distort of the
/// drink's [`DRINK_EFFECTS`] row weighted by `amount` (`amount²` for every kind
/// but 0), then [`PostOverrideCall::Apply`]. `None` for a kind past the table.
#[must_use]
pub fn drinking_calls(drink: u32, amount: f32) -> Option<Vec<PostOverrideCall>> {
    if amount == 0.0 {
        return Some(vec![PostOverrideCall::Revert {
            seconds: DRINK_SPRING_S,
        }]);
    }
    let kind = usize::try_from(drink).ok()?;
    let [blur, zoom, distort, frequency, speed, tint] = *DRINK_EFFECTS.get(kind)?;
    let colour = drink_colour(kind)?;
    let k = if drink == 0 { amount } else { amount * amount };
    Some(vec![
        PostOverrideCall::MotionBlur {
            amount: blur * k,
            zoom: (zoom - 1.0) * k + 1.0,
        },
        PostOverrideCall::Tint {
            a: k * tint,
            colour,
            b: 1.0,
        },
        PostOverrideCall::Distort {
            amount: distort * k,
            frequency,
            speed,
        },
        PostOverrideCall::Apply {
            seconds: DRINK_SPRING_S,
        },
    ])
}

/// One override call (cinematic statements 82–86; the death path makes two of
/// them, a drink four): what the composition root hands [`PostOverride::call`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PostOverrideCall {
    /// 82: apply the override.
    Apply {
        /// Spring time, seconds.
        seconds: f32,
    },
    /// 83: the override bloom.
    Bloom {
        /// The override bloom.
        amount: f32,
    },
    /// 84: the motion blur override.
    MotionBlur {
        /// The history's alpha.
        amount: f32,
        /// The history's zoom ([`MotionBlur::zoom`]).
        zoom: f32,
    },
    /// 85: revert the override.
    Revert {
        /// Spring time, seconds; `0` drops the weight at once.
        seconds: f32,
    },
    /// 86: the override tint `(a, colour, b)`.
    Tint {
        /// Colour amount.
        a: f32,
        /// x, y, z (R, G, B) `0..=1` ([`palette_colour`]).
        colour: [f32; 3],
        /// Saturation term.
        b: f32,
    },
    /// A drink's distort `(amount, frequency, speed)`.
    Distort {
        /// The distortion's size.
        amount: f32,
        /// [`Distort::frequency`].
        frequency: f32,
        /// The phase's rate, per second.
        speed: f32,
    },
}

/// A value the override eases toward its target (`{value, target, velocity}`
/// at time [`VALUE_SPRING_S`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Eased {
    value: f32,
    target: f32,
    velocity: f32,
}

impl Eased {
    /// One step: [`Spring::advance`] at time 1.
    fn advance(&mut self, dt: f32) {
        let mut spring = Spring {
            time: VALUE_SPRING_S,
            value: self.value,
            target: self.target,
            velocity: self.velocity,
        };
        spring.advance(dt);
        self.value = spring.value;
        self.velocity = spring.velocity;
    }
}

/// The override.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostOverride {
    /// The weight's spring.
    pub weight: Spring,
    /// [`FLAG_BLOOM`] | [`FLAG_MOTION_BLUR`] | [`FLAG_TINT`].
    flags: u8,
    /// The bloom.
    bloom: Eased,
    /// The motion blur's amount and zoom.
    motion_blur: [Eased; 2],
    /// The tint's A and B.
    tint: [Eased; 2],
    /// The tint colour (x, y, z).
    tint_colour: [Eased; 3],
    /// The live colour while the override tint is live.
    colour: Option<[f32; 3]>,
    /// The environment's bloom.
    env_bloom: f32,
    /// This frame's bloom.
    live_bloom: f32,
    /// This frame's motion blur.
    live_motion_blur: MotionBlur,
    /// The distort's amount, frequency and speed.
    distort: [Eased; 3],
    /// The distort's phase.
    distort_phase: f32,
    /// This frame's distortion, while the override and a distort are live.
    live_distort: Option<Distort>,
}

impl Default for PostOverride {
    /// The initial state: time `1.0`, weight and target 0.
    fn default() -> Self {
        Self {
            weight: Spring {
                time: 1.0,
                value: 0.0,
                target: 0.0,
                velocity: 0.0,
            },
            flags: 0,
            bloom: Eased::default(),
            motion_blur: [Eased::default(); 2],
            tint: [Eased::default(); 2],
            tint_colour: [Eased::default(); 3],
            colour: None,
            env_bloom: 0.0,
            live_bloom: 0.0,
            live_motion_blur: MOTION_BLUR_BASE,
            distort: [Eased::default(); 3],
            distort_phase: 0.0,
            live_distort: None,
        }
    }
}

impl PostOverride {
    /// The player died: nothing while `observer`.
    pub fn player_died(&mut self, observer: bool) {
        if observer {
            return;
        }
        self.apply(DEATH_APPLY_S);
        self.tint(DEATH_TINT_A, DEATH_TINT_COLOUR, DEATH_TINT_B);
    }

    /// The player was resurrected: nothing while `observer`.
    pub fn player_resurrected(&mut self, observer: bool) {
        if observer {
            return;
        }
        self.revert(RESURRECT_REVERT_S);
    }

    /// One call ([`PostOverrideCall`]).
    pub fn call(&mut self, call: PostOverrideCall) {
        match call {
            PostOverrideCall::Apply { seconds } => self.apply(seconds),
            PostOverrideCall::Bloom { amount } => self.bloom(amount),
            PostOverrideCall::MotionBlur { amount, zoom } => self.motion_blur(amount, zoom),
            PostOverrideCall::Revert { seconds } => self.revert(seconds),
            PostOverrideCall::Tint { a, colour, b } => self.tint(a, colour, b),
            PostOverrideCall::Distort {
                amount,
                frequency,
                speed,
            } => self.distort(amount, frequency, speed),
        }
    }

    /// Sets the distort's targets `(amount, frequency, speed)`.
    /// The first call since the override went off starts the amount and the
    /// phase at 0 and the frequency and speed at the call's.
    pub fn distort(&mut self, amount: f32, frequency: f32, speed: f32) {
        let [a, f, s] = &mut self.distort;
        a.target = amount;
        f.target = frequency;
        s.target = speed;
        if self.flags & FLAG_DISTORT == 0 {
            self.flags |= FLAG_DISTORT;
            a.value = 0.0;
            self.distort_phase = 0.0;
            f.value = frequency;
            s.value = speed;
        }
    }

    /// Applies the override: target 1, the spring's time.
    pub fn apply(&mut self, seconds: f32) {
        self.weight.target = 1.0;
        if seconds > 0.0 && seconds.is_finite() {
            self.weight.time = seconds;
        } else {
            // OURS: no spring time (`2 / 0` makes the weight NaN): the weight
            // snaps on, as `revert(0)` snaps it off.
            self.weight.value = 1.0;
        }
    }

    /// Reverts the override: `s == 0` drops the weight
    /// (its velocity kept), else re-times the spring; the target goes to 0.
    pub fn revert(&mut self, seconds: f32) {
        if seconds == 0.0 {
            self.weight.value = 0.0;
        } else {
            self.weight.time = seconds;
        }
        self.weight.target = 0.0;
    }

    /// Sets the override bloom's target. The first call
    /// since the override went off starts the value at the environment's
    /// bloom (its velocity kept).
    pub fn bloom(&mut self, amount: f32) {
        self.bloom.target = amount;
        if self.flags & FLAG_BLOOM == 0 {
            self.bloom.value = self.env_bloom;
            self.flags |= FLAG_BLOOM;
        }
    }

    /// Sets the motion blur override's targets; the first call starts the
    /// values there too.
    pub fn motion_blur(&mut self, amount: f32, zoom: f32) {
        let [a, b] = &mut self.motion_blur;
        a.target = amount;
        b.target = zoom;
        if self.flags & FLAG_MOTION_BLUR == 0 {
            a.value = amount;
            b.value = zoom;
            self.flags |= FLAG_MOTION_BLUR;
        }
    }

    /// Sets the override tint's targets; the
    /// first call starts the values there too.
    pub fn tint(&mut self, a: f32, colour: [f32; 3], b: f32) {
        self.tint[0].target = a;
        self.tint[1].target = b;
        for (eased, c) in self.tint_colour.iter_mut().zip(colour) {
            eased.target = c;
        }
        if self.flags & FLAG_TINT == 0 {
            self.tint[0].value = a;
            self.tint[1].value = b;
            for (eased, c) in self.tint_colour.iter_mut().zip(colour) {
                eased.value = c;
            }
            self.flags |= FLAG_TINT;
        }
    }

    /// Sets the environment's bloom, which
    /// [`PostOverride::advance`] lerps from and [`PostOverride::bloom`]
    /// starts at.
    pub fn set_env_bloom(&mut self, bloom: f32) {
        self.env_bloom = bloom;
    }

    /// Drops the override (a map change): weight and
    /// target 0, the flags and the environment's bloom 0; the time kept.
    pub fn reset(&mut self) {
        self.weight.value = 0.0;
        self.weight.target = 0.0;
        // A velocity that is not finite would carry a NaN into every later
        // override (OURS).
        if !self.weight.velocity.is_finite() {
            self.weight.velocity = 0.0;
        }
        self.flags = 0;
        self.colour = None;
        self.env_bloom = 0.0;
        self.live_bloom = 0.0;
        self.live_motion_blur = MOTION_BLUR_BASE;
        self.live_distort = None;
    }

    /// This frame's distortion ([`Distort::drawn`] decides whether the
    /// render draws it), `None` while no distort is live.
    #[must_use]
    pub const fn live_distort(&self) -> Option<Distort> {
        self.live_distort
    }

    /// Whether the override is live (`w > 1/512 || target > 0`, as
    /// [`PostOverride::advance`] tests it).
    #[must_use]
    pub fn live(&self) -> bool {
        self.weight.value > LIVE_EPSILON || self.weight.target > 0.0
    }

    /// This frame's bloom (the grey and the bloom combine read it). It is the
    /// environment's, lerped toward the override's by
    /// `w` while an override bloom is live.
    #[must_use]
    pub const fn live_bloom(&self) -> f32 {
        self.live_bloom
    }

    /// This frame's motion blur, drawn when [`MotionBlur::drawn`].
    #[must_use]
    pub const fn live_motion_blur(&self) -> MotionBlur {
        self.live_motion_blur
    }

    /// Advances `dt` seconds over the environment's tint and returns the
    /// frame's tint. [`PostOverride::live_bloom`] and
    /// [`PostOverride::live_motion_blur`] hold this frame's values after it.
    pub fn advance(&mut self, dt: f32, env: EnvTint) -> LiveTint {
        self.weight.advance(dt);
        let at_env = LiveTint {
            a: env.a,
            b: env.b,
            colour: env.colour,
        };
        if !self.live() {
            // The override is off: the environment's values, flags cleared.
            self.flags = 0;
            self.colour = None;
            self.live_bloom = self.env_bloom;
            self.live_motion_blur = MOTION_BLUR_BASE;
            self.live_distort = None;
            return at_env;
        }
        self.weight.advance(dt);
        let w = self.weight.value;
        let lerp = |from: f32, to: f32| from + w * (to - from);
        self.live_distort = if self.flags & FLAG_DISTORT == 0 {
            None
        } else {
            for eased in &mut self.distort {
                eased.advance(dt);
            }
            let [a, f, s] = self.distort;
            self.distort_phase += dt * s.value;
            Some(Distort {
                amount: w * a.value,
                frequency: f.value,
                phase: self.distort_phase,
            })
        };
        self.live_bloom = if self.flags & FLAG_BLOOM == 0 {
            self.env_bloom
        } else {
            self.bloom.advance(dt);
            lerp(self.env_bloom, self.bloom.value)
        };
        self.live_motion_blur = if self.flags & FLAG_MOTION_BLUR == 0 {
            MOTION_BLUR_BASE
        } else {
            let [a, b] = &mut self.motion_blur;
            a.advance(dt);
            b.advance(dt);
            MotionBlur {
                amount: lerp(MOTION_BLUR_BASE.amount, a.value),
                zoom: lerp(MOTION_BLUR_BASE.zoom, b.value),
            }
        };
        if self.flags & FLAG_TINT == 0 {
            self.colour = None;
            return at_env;
        }
        for eased in self.tint.iter_mut().chain(&mut self.tint_colour) {
            eased.advance(dt);
        }
        // From last frame's colour (the environment's on the first live frame).
        let last = self.colour.unwrap_or(env.colour);
        let colour = std::array::from_fn(|i| {
            let to = self.tint_colour.get(i).map_or(0.0, |e| e.value);
            let from = last.get(i).copied().unwrap_or_default();
            from + w * (to - from)
        });
        self.colour = Some(colour);
        LiveTint {
            a: lerp(env.a, self.tint[0].value),
            b: lerp(env.b, self.tint[1].value),
            colour,
        }
    }
}
