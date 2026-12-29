//! The pregame character light rig, **the scene's own lights**, and the two
//! open questions beside them.
//!
//! Two things build a rig here and they are not rivals. [`KEY`] and [`FILL`]
//! are the *character doll's* own light zone. [`rig_uniform_from_scene`] is
//! the other: a game model carries its own light table, and those lights join
//! the chapter's key light, so a scene lights itself. The doll's rig is the
//! fallback for a scene that declares nothing — not a competitor to one that
//! does.
//!
//! # The character lights
//!
//! The character has a light zone of its own, with **exactly two** directional
//! lights.
//!
//! # The stored key direction is NOT unit length
//!
//! `|key| = 0.999_080_741`, an error of `9.19e-4` — four orders of magnitude
//! larger than an `f32` round trip of six decimal places, so it is the data and
//! not a typing error. It is within `0.01` of unit length and fails exact, so
//! Eden **normalises in Rust, once, at construction** — never in the shader and
//! never per fragment. Two tests pin it: one at `1e-2` (so a mistyped value
//! fires) and one at `1e-6` (so a silently skipped normalisation fires).
//!
//! # Two open points
//!
//! * **The ambient term is a COLOUR** — see [`LightRig::ambient_colour`]. It
//!   arrives as *data*, from the scene, because a chapter's ambient belongs to
//!   that chapter and not to the renderer; [`DIAGNOSTIC_AMBIENT`] is the
//!   scene-free fallback and is still Eden's own number, labelled as such.
//! * **The direction sense** — whether the stored vector points the way the light travels
//!   or the way to the light. [`DirSense`] is the one place the question lives, and it is
//!   **unobservable**: the fragment shader takes `abs(dot(N, L))`, and `abs` is invariant
//!   under the sign. The constant and its test exist for the day `abs()` is dropped — see
//!   [`to_light_under`] for the **three** conditions that day requires.

use vulkano::buffer::BufferContents;

/// One directional light of the pregame character rig.
///
/// `direction` is **as stored**: in game world space, neither unit length nor
/// sense-resolved. Both happen in [`to_light_under`].
#[derive(Debug, Clone, Copy)]
pub struct DirectionalLight {
    /// Diffuse colour, `rgbA / 255`.
    pub colour: [f32; 3],
    /// The scale the colour is multiplied by.
    pub intensity: f32,
    /// The direction, exactly as stored.
    pub direction: [f32; 3],
}

/// The warm key light, the rig's first row. Its colour bytes are **B, G, R**,
/// so red is the third byte (`eden_assets::pregame::device_rgb`).
///
/// Read in the game's world space — world up is `−Z`, so `+z` points **down** — the key
/// is mostly along `−y` with a downward component: a key light from above.
pub const KEY: DirectionalLight = DirectionalLight::stored(
    [134, 164, 209],
    0x3eb1_a9fc,
    [0x3e60_bb6f, 0xbf58_8909, 0x3ef7_f738],
);

/// The cool fill, the rig's second row (bytes B, G, R as in [`KEY`]); its
/// direction is purely horizontal and exactly unit length.
pub const FILL: DirectionalLight = DirectionalLight::stored(
    [255, 205, 125],
    0x3ea5_7eaa,
    [0x0000_0000, 0xbf80_0000, 0x0000_0000],
);

/// [`KEY`]'s ambient colour (B, G, R).
const KEY_AMBIENT_BGR: [u8; 3] = [112, 98, 98];
/// [`FILL`]'s ambient colour (B, G, R).
const FILL_AMBIENT_BGR: [u8; 3] = [0, 0, 0];

/// A stored colour (B, G, R) as RGB in `0..=1`.
const fn bgr_unit([b, g, r]: [u8; 3]) -> [f32; 3] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

impl DirectionalLight {
    /// A rig row as stored: colour A bytes (B, G, R), the scale's bits and
    /// the direction's bits.
    #[must_use]
    pub const fn stored(bgr: [u8; 3], scale: u32, [x, y, z]: [u32; 3]) -> Self {
        Self {
            colour: bgr_unit(bgr),
            intensity: f32::from_bits(scale),
            direction: [f32::from_bits(x), f32::from_bits(y), f32::from_bits(z)],
        }
    }
}

/// The doll zone's own ambient at base 1.0, RGB: [`KEY`]'s ambient colour plus
/// [`FILL`]'s. A zone's ambient is the sum of its lights'.
///
/// Each row's ambient is taken at `base`, `0.5` with mod2x lighting and `1.0`
/// without, in a zone exclusive of the default one. Scale by the base before
/// use.
pub const DOLL_AMBIENT: [f32; 3] = {
    let [kr, kg, kb] = bgr_unit(KEY_AMBIENT_BGR);
    let [fr, fg, fb] = bgr_unit(FILL_AMBIENT_BGR);
    [kr + fr, kg + fg, kb + fb]
};

/// **Eden's diagnostic ambient, NOT a game value, and not the one the
/// pregame draws with.**
///
/// Kept, and kept grey, for the callers that have no scene: the synthetic
/// picture fixtures. Its one property is that it is the floor which keeps
/// an unlit surface **visibly inked**, so *"nothing drew"* and *"drew but is
/// unlit"* cannot both be black. `0.70 × 0.25 × 255 = 44.6` against an ink
/// threshold of 32 — pinned by
/// `the_ambient_floor_keeps_the_darkest_pixel_above_the_ink_threshold`, over
/// the darkest channel of [`PART_COLOURS`] rather than over a number quoted
/// in prose.
///
/// **Not a normalised rig:** `1 − (0.347 + 0.323) = 0.330` looks like a rig normalised to unit
/// total. It uses the intensities and **ignores the light colours**, which are
/// below 1 in every channel: the colour-weighted sums are `0.505, 0.483,
/// 0.443`, so there is no channel in which the three terms sum to white. The
/// coincidence is in a quantity the shader never uses.
///
/// The directions are the game's; this number is Eden's.
///
/// **Production passes the scene's own ambient instead** — see
/// [`rig_uniform_with_ambient`]. A `[f32; 3]` and not an `f32` for the reason
/// [`LightRig::ambient_colour`] gives: the real value is not grey, and a
/// scalar fallback for a vector quantity is a different *shape* from the
/// thing it falls back for, which is how the two silently stop agreeing.
pub const DIAGNOSTIC_AMBIENT: [f32; 3] = [0.25, 0.25, 0.25];

/// The offscreen clear colour for the 3D pass: **dark magenta, and
/// chromatically unreachable by the shader.**
///
/// The rig is cool blue plus warm amber over a light base, and no combination
/// of the two produces a colour with a **zero green channel**. So *"nothing
/// drew"* is a **hue**, not a darkness, and cannot be confused with a dim
/// render at any exposure — which is the discriminator the black-frame
/// objection turns on. Pinned by
/// `the_clear_colour_is_unreachable_by_the_shader`.
pub const CLEAR_COLOUR: [f32; 4] = [0.06, 0.0, 0.06, 1.0];

/// Per-part base colours, indexed by draw order and wrapped.
///
/// Distinct colours are not decoration: with **one** flat colour, two
/// overlapping parts produce identical images whether the depth buffer works
/// or not, so a reverse-draw-order assertion would have no teeth. They also
/// make the picture legible to a human as separate parts, and they survive the
/// ambient floor, because `base × ambient` preserves hue.
///
/// Every channel is ≥ 0.70 so that `channel × AMBIENT` stays above the ink
/// threshold; that bound is an assertion, not this sentence.
pub const PART_COLOURS: [[f32; 3]; 6] = [
    [0.85, 0.85, 0.90],
    [0.92, 0.72, 0.70],
    [0.70, 0.90, 0.72],
    [0.72, 0.76, 0.95],
    [0.92, 0.90, 0.70],
    [0.78, 0.92, 0.92],
];

/// Which way the stored direction points. Not known.
///
/// The shader receives a vector **from the surface toward the light** and
/// contains no sign of its own, so this enum is the only place the question
/// lives.
///
/// Assumed: [`DirSense::FromLight`], from the up axis rather than the shader:
/// the game's world up is `−Z`, so the key's `z = +0.484` points **downward**.
/// Read as *"the direction the light travels"* the key is above the character
/// and shines down, which is what a key light does. Read the other way it is
/// **below** the character, which is a horror-film convention and not what a
/// character-select screen does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirSense {
    /// The stored vector is the direction the light travels.
    FromLight,
    /// The stored vector already points at the light.
    TowardLight,
}

/// The sense Eden builds the rig with.
pub const RIG_DIR_SENSE: DirSense = DirSense::FromLight;

/// A **unit** vector from the surface toward the light, under `sense`.
///
/// Takes the sense as a parameter so the constant above is testable rather
/// than decorative: `the_direction_sense_constant_changes_the_shading_input`
/// asserts the two senses give opposite vectors, which is what makes a
/// constant nobody reads impossible to leave silently wrong.
///
/// **No configuration of this changes a single pixel**, because the fragment
/// shader takes `abs(dot(N, L))` and `abs(dot(N, −L))` is identical. **The
/// condition for dropping `abs()` is a CONJUNCTION, and naming one half of it
/// is how it gets acted on early.** `abs()` is absorbing **three** separate
/// unknowns at once, and `max(·, 0)` is correct only when **all three** are
/// settled:
///
/// 1. **the winding**, which is left open and culling-off dissolves
///    — with culling off, every back face you can see has a normal pointing
///    away from the camera, and `max` would render it at ambient only;
/// 2. **this constant** — whether the stored direction is to-light or
///    from-light;
/// 3. **whether the game's stored vertex normals point outward**, which is not
///    known either.
///
/// So *"when the winding is settled"* is **not** the trigger. Winding alone
/// leaves 2 and 3 load-bearing, and each of them independently turns `max`
/// into a half-black character — the symptom that reads as a decode failure
/// and that this code is built to keep off the screen. The value of `abs()` is
/// precisely that it makes all three unobservable at once; the value of this
/// constant is that when the conjunction is finally met there is **one** place
/// to change and a test that notices.
#[must_use]
pub fn to_light_under(sense: DirSense, direction: [f32; 3]) -> [f32; 3] {
    let signed = match sense {
        DirSense::FromLight => [-direction[0], -direction[1], -direction[2]],
        DirSense::TowardLight => direction,
    };
    let len_sq = signed[0] * signed[0] + signed[1] * signed[1] + signed[2] * signed[2];
    if !len_sq.is_finite() || len_sq <= 0.0 {
        // Unreachable for the two constants above, which the unit-length
        // tests pin. Written so that a zero vector could never become a NaN
        // in a dot product, rather than as a code path anything takes.
        return [0.0, 0.0, 0.0];
    }
    let len = len_sq.sqrt();
    [signed[0] / len, signed[1] / len, signed[2] / len]
}

/// The rig as the fragment shader receives it: **set 0, binding 0, 64 bytes,
/// std140**, four `vec4`s.
///
/// A uniform buffer and not a push constant because it changes **per frame**
/// while the push constants change **per draw** — and because the arithmetic
/// forbids the alternative: `mvp 64 + base 16 + four rig vec4s 64` is **144
/// bytes** against a guaranteed `maxPushConstantsSize` of **128**. 144 works
/// on desktop drivers reporting 256 and fails pipeline-layout creation on a
/// conforming floor device, which is the exact class
/// [`CapabilityProfile::floor`](crate::CapabilityProfile) exists to keep Eden
/// inside.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
pub struct LightRig {
    /// `xyz` = the key's unit to-light vector, `w` = its intensity.
    pub key_dir_intensity: [f32; 4],
    /// `rgb` = the key's colour, `w` **unused and written `0.0`**.
    ///
    /// The ambient is not carried here as a scalar, and the `w` is left dead
    /// rather than reused: two homes for one quantity is how the copyable one
    /// drifts.
    pub key_colour: [f32; 4],
    /// `xyz` = the fill's unit to-light vector, `w` = its intensity.
    pub fill_dir_intensity: [f32; 4],
    /// `rgb` = the fill's colour, `w` unused and written `0.0`.
    pub fill_colour: [f32; 4],
    /// `rgb` = **the ambient, as a colour**, `w` unused and written `0.0`.
    ///
    /// # The shape decision, stated rather than papered over
    ///
    /// The pregame ambient is `((112, 98, 98), 1.0)`, in `eden-assets`
    /// as `pregame::chapters::CH1`/`CH2`'s `Ambient`. **It is a colour, and
    /// this block's old home for it was a scalar**, so one of the two had to
    /// move.
    ///
    /// **It is widened to a `vec3`, not reduced to a scalar.** The bytes
    /// `(112, 98, 98)` are B, G, R (as in [`KEY`]), so the colour is
    /// `(98, 98, 112) / 255` = `(0.384, 0.384, 0.439)`: blue exceeds the other
    /// two by `0.055`, a cool cast worth 14 % of the channel. And this term is
    /// the rig's **dominant** one — larger than the key's `0.347 × colour` and
    /// the fill's `0.323 × colour` — so it tints every texel of the character.
    /// Every scalar reduction discards it: the luminance (`0.398`) renders the
    /// skin neutral grey where the game's is tinted, and the maximum (`0.439`)
    /// over-lifts red and green.
    ///
    /// # Why appending is safe
    ///
    /// **Pure append.** The four vectors above keep std140 offsets
    /// `0 / 16 / 32 / 48`, so `mesh.frag`'s existing key/fill pairing is
    /// untouched; this one lands at **64**. (The block has since grown again,
    /// by append, to carry the omni array — see [`LightRig::omni_count`].)
    /// It could not have gone in the push constants: those are capped at the
    /// guaranteed `maxPushConstantsSize` of 128 by a `const` guard, and the
    /// rig is per-frame data in any case.
    pub ambient_colour: [f32; 4],
    /// `x` = how many entries of the two arrays below are live, as a float
    /// because std140 has no integer-friendly scalar slot here and the shader
    /// only ever compares it. `y` = **map-light mode** (`1.0`): `max(N.L, 0)`
    /// and the whole sum saturated, per [`crate::map_light`]; `0.0` keeps
    /// `abs()` and the open sum. `zw` unused and written `0.0`.
    ///
    /// **Appended at offset 80**, after [`LightRig::ambient_colour`] kept 64.
    pub omni_count: [f32; 4],
    /// Per omni light: `xyz` = **world-space** position, `w` = the hard cutoff
    /// distance (`far`).
    ///
    /// The cutoff is hard: **the whole term is multiplied by 0 or 1** — there
    /// is no fade band and no smoothstep.
    pub omni_pos_far: [[f32; 4]; RIG_OMNI_SLOTS],
    /// Per omni light: `rgb` = `colour * intensity / 255` and `w` = the
    /// **attenuation reference distance**, inside which the term is at full
    /// strength.
    ///
    /// See [`OMNI_ATTENUATION_REFERENCE_DIVISOR`] for where `w` comes from.
    pub omni_colour_ref: [[f32; 4]; RIG_OMNI_SLOTS],
    /// **The pregame character's own light zone** (appended at 352), which a
    /// part marked by `Scene::set_character_zone` is lit by **instead of**
    /// everything above: `xyz` = its first directional's unit to-light
    /// vector, `w` unused. Written by [`LightRig::set_character_zone`];
    /// zero (and so unread) everywhere else.
    ///
    /// Chapters 3 and 4 light the character with a zone of their own (the
    /// chapter environment's character lights), which excludes the default
    /// zone. So the scene's key, its ambient and its models' omni lights never
    /// reach the character.
    pub zone_key_dir: [f32; 4],
    /// `rgb` = the zone's first directional, `colour * intensity / 255` in
    /// RGB; `w` unused.
    pub zone_key_colour: [f32; 4],
    /// As [`LightRig::zone_key_dir`], for the zone's second directional.
    pub zone_fill_dir: [f32; 4],
    /// As [`LightRig::zone_key_colour`], for the zone's second directional.
    pub zone_fill_colour: [f32; 4],
    /// `rgb` = the zone's ambient (the sum of its lights' ambient colours: every contributing
    /// light's ambient accumulates); `w` = `1.0` when the directionals take the mod2x
    /// wrap-and-square (a mod2x material's), `0.0` for plain `max(N.L, 0)`.
    pub zone_ambient: [f32; 4],
    /// `rgb` = the sun, colour times intensity, that the translated materials'
    /// light constants are filled with, `w` = `1.0` when set (appended at 432;
    /// zero: the key itself). Those constants are written once, as a part
    /// loads; where the sun changes after that (Day and Night), `dx9s.vert`
    /// scales them by the key over this ([`LightRig::with_constant_sun`]).
    pub constant_sun: [f32; 4],
    /// `rgb` = the share of its colour a painted surface keeps
    /// (`dx9s::Options::painted`), `w` = `1.0` when set (appended at 448;
    /// zero: all of it). Its daylight is in its textures and no light above
    /// reaches it, so at night it would stay as bright as at noon
    /// ([`LightRig::with_painted_light`]).
    pub painted_light: [f32; 4],
}

impl LightRig {
    /// The same rig under which painted surfaces keep `share` of their colour
    /// ([`LightRig::painted_light`]).
    #[must_use]
    pub const fn with_painted_light(mut self, share: [f32; 3]) -> Self {
        self.painted_light = [share[0], share[1], share[2], 1.0];
        self
    }

    /// The same rig whose light constants are filled with `sun` (colour times
    /// intensity) and follow the key from there
    /// ([`LightRig::constant_sun`]).
    #[must_use]
    pub const fn with_constant_sun(mut self, sun: [f32; 3]) -> Self {
        self.constant_sun = [sun[0], sun[1], sun[2], 1.0];
        self
    }

    /// The sun a part's light constants are filled with, `w` 0.
    #[must_use]
    pub fn sun_constant(&self) -> [f32; 4] {
        let [r, g, b, set] = self.constant_sun;
        if set > 0.5 {
            return [r, g, b, 0.0];
        }
        let [r, g, b, _] = self.key_colour;
        let [.., intensity] = self.key_dir_intensity;
        [r * intensity, g * intensity, b * intensity, 0.0]
    }

    /// Fills the character-zone block ([`LightRig::zone_key_dir`] and the
    /// four after it) from the zone's directionals (as stored: the direction
    /// the light **travels**, [`RIG_DIR_SENSE`]) and its summed `ambient`,
    /// `wrap` for a mod2x scene. Lights past the second are dropped and a
    /// missing one is dark, as [`rig_uniform_from_scene`]'s two slots.
    pub fn set_character_zone(
        &mut self,
        lights: &[DirectionalLight],
        ambient: [f32; 3],
        wrap: bool,
    ) {
        let slot = |light: Option<&DirectionalLight>| match light {
            Some(light) => {
                let to = to_light_under(RIG_DIR_SENSE, light.direction);
                let c = light.colour.map(|v| v * light.intensity);
                ([to[0], to[1], to[2], 0.0], [c[0], c[1], c[2], 0.0])
            }
            None => ([0.0; 4], [0.0; 4]),
        };
        (self.zone_key_dir, self.zone_key_colour) = slot(lights.first());
        (self.zone_fill_dir, self.zone_fill_colour) = slot(lights.get(1));
        self.zone_ambient = [
            ambient[0],
            ambient[1],
            ambient[2],
            f32::from(u8::from(wrap)),
        ];
    }
}

/// The rig, normalised and sense-resolved, ready to write to the GPU.
///
/// Every convention lives here, in Rust, with a test on it. **The shader
/// contains no sign, no normalisation of a light direction and no constant.**
#[must_use]
pub fn rig_uniform() -> LightRig {
    rig_uniform_under(RIG_DIR_SENSE)
}

/// The rig with the **scene's own ambient colour**, which is what production
/// draws with.
///
/// `ambient` is `colour * intensity / 255` — exactly what
/// `eden_assets::pregame::Ambient::scaled_colour` returns, and the reason
/// this takes a value rather than reading a constant: a chapter's ambient
/// belongs to that chapter, not to the renderer. Chapters 1 and 2 supply
/// `(112, 98, 98) × 1.0`; Chapters 3 and 4 have zone lights with **no
/// ambient at all**, so a caller holding `None` passes
/// [`DIAGNOSTIC_AMBIENT`] and knows that it did.
#[must_use]
pub fn rig_uniform_with_ambient(ambient: [f32; 3]) -> LightRig {
    rig_uniform_under_with_ambient(RIG_DIR_SENSE, ambient)
}

/// The rig built under a caller-supplied sense.
///
/// **This exists for comparing the two senses and for nothing else.** The sense
/// is not known from the game's data, so render the same frame twice, once
/// under each sense, and look at the pair. Under `abs(dot(N, L))` the two are
/// expected to be **identical**, and measuring that is worth more than asserting
/// it from the algebra.
#[must_use]
pub fn rig_uniform_under(sense: DirSense) -> LightRig {
    rig_uniform_under_with_ambient(sense, DIAGNOSTIC_AMBIENT)
}

/// The rig under a caller-supplied sense **and** a caller-supplied ambient —
/// the one constructor the other three delegate to, so there is exactly one
/// place the block is laid out.
#[must_use]
pub fn rig_uniform_under_with_ambient(sense: DirSense, ambient: [f32; 3]) -> LightRig {
    let key = to_light_under(sense, KEY.direction);
    let fill = to_light_under(sense, FILL.direction);
    LightRig {
        key_dir_intensity: [key[0], key[1], key[2], KEY.intensity],
        key_colour: [KEY.colour[0], KEY.colour[1], KEY.colour[2], 0.0],
        fill_dir_intensity: [fill[0], fill[1], fill[2], FILL.intensity],
        fill_colour: [FILL.colour[0], FILL.colour[1], FILL.colour[2], 0.0],
        ambient_colour: [ambient[0], ambient[1], ambient[2], 0.0],
        ..NO_OMNI
    }
}

/// The appended omni block, empty — the value every constructor that has no
/// scene omni lights spreads in.
///
/// A `const` and not a `Default` impl: [`LightRig`] is a GPU layout type and a
/// `Default` on it would invite construction of a rig with **no rig in it**,
/// which is a black frame rather than a compile error.
const NO_OMNI: LightRig = LightRig {
    key_dir_intensity: [0.0; 4],
    key_colour: [0.0; 4],
    fill_dir_intensity: [0.0; 4],
    fill_colour: [0.0; 4],
    ambient_colour: [0.0; 4],
    omni_count: [0.0; 4],
    omni_pos_far: [[0.0; 4]; RIG_OMNI_SLOTS],
    omni_colour_ref: [[0.0; 4]; RIG_OMNI_SLOTS],
    zone_key_dir: [0.0; 4],
    zone_key_colour: [0.0; 4],
    zone_fill_dir: [0.0; 4],
    zone_fill_colour: [0.0; 4],
    zone_ambient: [0.0; 4],
    constant_sun: [0.0; 4],
    painted_light: [0.0; 4],
};

/// How many omni lights one draw may carry: **eight**. The most lights any
/// retail model declares is **four**.
pub const RIG_OMNI_SLOTS: usize = 8;

/// The divisor that turns an omni light's `far` distance into the reference
/// distance its attenuation is `1.0` at.
///
/// It is one named constant precisely so that, if it is ever wrong, exactly one
/// number has to change.
pub const OMNI_ATTENUATION_REFERENCE_DIVISOR: f32 = 32.0;

/// One omni light, as the rig receives it.
///
/// **Every model light in retail is omni** — see
/// `eden_assets::material::lights`. The directional path is the one with no
/// data behind it, not this one.
#[derive(Debug, Clone, Copy)]
pub struct OmniLight {
    /// **World space.** The record stores model space; rotating *and
    /// translating* by the model matrix is the caller's, exactly as it is for
    /// [`DirectionalLight`].
    pub position: [f32; 3],
    /// Diffuse colour, `rgb / 255`, paired with `intensity` rather than
    /// pre-multiplied.
    pub colour: [f32; 3],
    /// The record's intensity. [`OmniLight::radiance`] returns
    /// `colour * intensity`.
    pub intensity: f32,
    /// The hard cutoff distance — the light contributes **nothing** at or
    /// beyond it.
    ///
    /// `None` is the *unbounded* light: the record whose second
    /// attenuation float is the `0.0` sentinel. It is carried as `None` and not
    /// as `f32::INFINITY` because an infinity would reach the shader and make
    /// `reference / max(d, reference)` a `NaN` — the one arithmetic in this
    /// file that can produce a pixel the driver may fill with anything. **No
    /// retail record uses it**, so this is a defensive path and is labelled as
    /// one.
    pub far: Option<f32>,
}

impl OmniLight {
    /// `colour * intensity` — the only form the shader should see.
    #[must_use]
    pub fn radiance(&self) -> [f32; 3] {
        [
            self.colour[0] * self.intensity,
            self.colour[1] * self.intensity,
            self.colour[2] * self.intensity,
        ]
    }

    /// `(cutoff, reference)` as the shader consumes them, with the unbounded
    /// case resolved to finite numbers.
    ///
    /// An unbounded light becomes a cutoff of [`f32::MAX`], which no scene
    /// coordinate reaches, and a reference of `f32::MAX / 32`, which makes
    /// `reference / max(d, reference)` exactly `1.0` at every real distance.
    /// That reproduces "no attenuation, no cutoff" **in finite arithmetic**,
    /// which an infinity does not.
    #[must_use]
    pub fn cutoff_and_reference(&self) -> (f32, f32) {
        let far = self.far.unwrap_or(f32::MAX);
        (far, far / OMNI_ATTENUATION_REFERENCE_DIVISOR)
    }
}

/// How many directional lights the rig block can carry: **two**.
///
/// Not a design choice — it is the arithmetic of the block. The two
/// `dir_intensity` / `colour` pairs sit at std140 offsets `0/16` and `32/48`,
/// and `mesh.frag` pairs them by those offsets. A third pair means a new
/// uniform *and* a shader change, which is a different task from decoding the
/// lights.
pub const RIG_DIRECTIONAL_SLOTS: usize = 2;

/// The rig built from **the scene's own lights** instead of the character
/// doll's, under the scene's ambient.
///
/// This is what a lit scene draws with. `lights` are directional lights in
/// **world space**, already rotated out of model space by whoever placed the
/// model — see below.
///
/// # Where Eden reduces it
///
/// A model's lights and the chapter's key light light the same scene, so they
/// belong in one rig, which is this one.
///
/// **Eden's reduction: this block holds [`RIG_DIRECTIONAL_SLOTS`].** Lights
/// past the second are dropped, in file order: picking the brightest two would
/// be a ranking of Eden's invention. **Omni lights are dropped before they get
/// here** — the caller filters, because an omni light has a *position* and this
/// shader has no omni path at all; manufacturing a direction from a position
/// would shade the model from a plausible, wrong angle.
///
/// # Two things the caller owns, stated so they are not lost in transit
///
/// 1. **The direction is stored in model space** and is rotated by the model's
///    matrix — upper `3x3`, no translation — before use. This function does
///    **not** rotate; it takes world space.
/// 2. **A light crosses as plain primitives.** A light is not in the declared
///    seam set, so [`DirectionalLight`] is built
///    *here*, in `eden-render`, from `[f32; 3]` / `f32` scalars the asset side
///    hands over naming nothing.
///
/// # The empty case is the character rig, and that is deliberate
///
/// With no scene lights this returns exactly [`rig_uniform_with_ambient`] —
/// [`KEY`] and [`FILL`], the pregame character doll's own two-light zone,
/// which is **kept**. A scene that declares no lights of its own is lit the way
/// the character-select screen is, rather than going black.
///
/// # **No retail model light is directional, so this function is
/// the one with no data behind it**
///
/// Every retail model light is an omni light - a point light with a position,
/// not a direction. Chapter 1's `386733` declares **3**, all omni.
///
/// So a scene's *model* lights never arrive here. **Use
/// [`rig_uniform_from_scene_with_omni`] instead** - that is the constructor a
/// lit game scene actually needs. This one remains correct, is what the omni
/// constructor delegates to for the directional half, and is where a
/// directional light would go if one ever appeared - a chapter's own key light
/// is directional, and shares this block.
#[must_use]
pub fn rig_uniform_from_scene(lights: &[DirectionalLight], ambient: [f32; 3]) -> LightRig {
    rig_uniform_from_scene_under(RIG_DIR_SENSE, lights, ambient)
}

/// The rig from a scene's **omni** lights as well as its directional ones —
/// the constructor a lit scene actually uses, because every model light in
/// retail is omni.
///
/// `omni` are in **world space**. At most [`RIG_OMNI_SLOTS`] are taken, in
/// file order, for the reason [`rig_uniform_from_scene`] gives for its own
/// two: reordering by brightness would be a ranking of Eden's invention.
#[must_use]
pub fn rig_uniform_from_scene_with_omni(
    directional: &[DirectionalLight],
    omni: &[OmniLight],
    ambient: [f32; 3],
) -> LightRig {
    let mut rig = rig_uniform_from_scene_under(RIG_DIR_SENSE, directional, ambient);
    let taken = omni.len().min(RIG_OMNI_SLOTS);
    // `as` on a value already bounded by `RIG_OMNI_SLOTS`, which is 8.
    #[allow(clippy::cast_precision_loss)]
    let count = taken as f32;
    rig.omni_count = [count, 0.0, 0.0, 0.0];
    // Zipped over the destination arrays rather than indexed by `slot`: the
    // iterator cannot run off the end, so the bound is structural instead of
    // resting on the `min` above staying correct.
    let slots = rig
        .omni_pos_far
        .iter_mut()
        .zip(rig.omni_colour_ref.iter_mut());
    for ((pos_far, colour_ref), light) in slots.zip(omni.iter().take(taken)) {
        let (cutoff, reference) = light.cutoff_and_reference();
        let radiance = light.radiance();
        *pos_far = [
            light.position[0],
            light.position[1],
            light.position[2],
            cutoff,
        ];
        *colour_ref = [radiance[0], radiance[1], radiance[2], reference];
    }
    rig
}

/// [`rig_uniform_from_scene_with_omni`] under a chapter's **character-rig base
/// scale** — `SceneDesc::character_rig_base`, which is `1.0` for Chapters 1 and
/// 2 and `0.5` for Chapters 3 and 4.
///
/// # What the base multiplies, and the two halves are not the same operation
///
/// The character rig is two directional lights, each with a colour, a scale and
/// an ambient of its own. The base is `0.5` for Chapters 3 and 4, else `1.0`.
/// The colour is taken at `base * scale`, the ambient at `base` alone, both as
/// `rgb * intensity / 255`. So the two operations differ, and [`KEY`] and
/// [`FILL`] carry exactly those colours and scales. Scaling the two intensities
/// is therefore the whole of the first half, and it is what this does.
///
/// # The second half is NOT applied here, and the reason is *which* ambient
///
/// [`LightRig::ambient_colour`] carries the **chapter's** global-zone ambient —
/// `eden_client::SceneGeometry::ambient`, the environment's own ambient — and
/// **not** the rig's own. That one is not scaled: multiplying it here would
/// apply the character rig's scale to the environment's ambient, which is a
/// plausible-looking picture and a wrong one. The rig's own ambient times
/// `base` has no slot in this block, because Eden has **one** rig where there
/// are two light zones: that is an unmodelled difference rather than an
/// unapplied one.
///
/// # The base reaches only the character-rig fallback
///
/// A scene that declares its own directional lights fills the two slots from
/// the **global** zone, which the character rig never touches; scaling those would halve a
/// light that takes no base scale. So the scale applies exactly when
/// [`rig_uniform_from_scene`]'s documented empty case fired, which is what
/// `directional.is_empty()` tests.
#[must_use]
pub fn rig_uniform_from_scene_with_omni_at_base(
    directional: &[DirectionalLight],
    omni: &[OmniLight],
    ambient: [f32; 3],
    base: f32,
) -> LightRig {
    let mut rig = rig_uniform_from_scene_with_omni(directional, omni, ambient);
    if directional.is_empty() {
        rig.key_dir_intensity[3] *= base;
        rig.fill_dir_intensity[3] *= base;
    }
    rig
}

/// [`rig_uniform_from_scene`] under a caller-supplied sense, for the same
/// comparison [`rig_uniform_under`] exists for.
#[must_use]
pub fn rig_uniform_from_scene_under(
    sense: DirSense,
    lights: &[DirectionalLight],
    ambient: [f32; 3],
) -> LightRig {
    let Some(first) = lights.first() else {
        return rig_uniform_under_with_ambient(sense, ambient);
    };

    // A missing second light is DARK, not the character rig's fill. Falling
    // back per-slot would light a scene with one of its own lights and one of
    // the pregame doll's, which is a blend that exists nowhere in the game.
    let dark = DirectionalLight {
        colour: [0.0; 3],
        intensity: 0.0,
        direction: first.direction,
    };
    let second = lights.get(1).unwrap_or(&dark);

    let key = to_light_under(sense, first.direction);
    let fill = to_light_under(sense, second.direction);
    LightRig {
        key_dir_intensity: [key[0], key[1], key[2], first.intensity],
        key_colour: [first.colour[0], first.colour[1], first.colour[2], 0.0],
        fill_dir_intensity: [fill[0], fill[1], fill[2], second.intensity],
        fill_colour: [second.colour[0], second.colour[1], second.colour[2], 0.0],
        ambient_colour: [ambient[0], ambient[1], ambient[2], 0.0],
        ..NO_OMNI
    }
}

/// The brightest colour the shader can produce from `base` under `ambient`:
/// both lights at full incidence, plus the ambient floor.
///
/// Computed from the rig constants so that the clear-colour test derives the
/// achievable range rather than comparing against a number somebody typed.
#[must_use]
pub fn brightest_shaded(base: [f32; 3], ambient: [f32; 3]) -> [f32; 3] {
    let mut out = [0.0; 3];
    for (slot, (((key, fill), base), ambient)) in out.iter_mut().zip(
        KEY.colour
            .iter()
            .zip(FILL.colour.iter())
            .zip(base.iter())
            .zip(ambient.iter()),
    ) {
        let lit = ambient + key * KEY.intensity + fill * FILL.intensity;
        *slot = (base * lit).min(1.0);
    }
    out
}

/// The darkest colour the shader can produce from `base` under `ambient`: the
/// ambient floor alone, which is what an entirely unlit surface renders at.
///
/// Per channel, because the ambient is a colour: a warm ambient's darkest
/// **blue** is dimmer than its darkest red, and the ink threshold has to be
/// cleared by the dimmest channel rather than by an average.
#[must_use]
pub fn darkest_shaded(base: [f32; 3], ambient: [f32; 3]) -> [f32; 3] {
    [
        base[0] * ambient[0],
        base[1] * ambient[1],
        base[2] * ambient[2],
    ]
}

/// The two light constants that shade **terrain**.
///
/// # Terrain is not lit by the rig, and that is the point of this type
///
/// [`LightRig`] models a per-vertex directional/omni rig. **Terrain does not
/// use one.** The whole surface takes a single flat sun-plus-ambient colour
/// from two constants, and its spatial variation comes from the per-cell
/// terrain lightmap plate. The two multiply at the shader.
///
/// So a caller drawing terrain wants this, not [`rig_uniform`].
///
/// # Two composites, and this type carries both
///
/// **Eden draws the per-vertex `N·L` composite**, not the two-constant lerp.
///
/// That composite needs two things the pair above cannot express — the sun
/// colour **before** its `dir.z` scale and before the sum clamps, and the sun's
/// direction — so [`TerrainLight::sun_colour`] and
/// [`TerrainLight::sun_direction`] are carried beside them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TerrainLight {
    /// The ambient term alone, **RGBA**, `w = 1.0`.
    ///
    /// Not clamped — only the sum is. See [`terrain_light`].
    ///
    /// **The `N·L` composite reads this too**, saturated: `ambient[i] =
    /// byte[2-i]/255 * ambientIntensity`, this field's `rgb`.
    pub ambient: [f32; 4],
    /// Ambient plus the sun's contribution, **RGBA**, saturated per channel at
    /// `1.0`, `w = 1.0`.
    ///
    /// **The two-constant lerp's second constant.**
    /// The `N·L` composite does not use it: it sums `saturate(sunColour · ndl)`
    /// with `saturate(ambient)` per pixel instead, so the `dir.z` scale and the
    /// clamp folded in here are both replaced.
    pub diffuse_plus_ambient: [f32; 4],
    /// The sun's colour times its intensity, **RGB**, and **neither scaled by
    /// `dir.z` nor clamped** — the `N·L` composite's sun.
    ///
    /// Channel for channel: the BGR reversal, the `/255`, the intensity, and
    /// **nothing else**. It is deliberately *not*
    /// [`TerrainLight::diffuse_plus_ambient`] with the ambient subtracted back
    /// out: that value has already been through `dir.z` and a `saturate`, and
    /// neither is invertible.
    pub sun_colour: [f32; 3],
    /// The sun's direction of travel, `(cos a, 0, sin a)`, from which the `N·L`
    /// composite takes `ndl = saturate(dot(n, -normalize(sun)))`.
    ///
    /// **UNFLIPPED** (see
    /// `eden_assets::map::sky::GlobalRecord::sun_direction`): `x` and `z` are
    /// not negated when `z < 0`.
    pub sun_direction: [f32; 3],
}

/// Everything the terrain shaders need about a map's **environment**: its two
/// light constants and its fog. **Set 0, binding 1, 128 bytes, std140** — eight
/// `vec4`s, and the size is asserted by
/// `tests::the_terrain_environment_block_is_eight_vec4s`.
///
/// # Why a uniform and not the push block
///
/// The same arithmetic that moved [`crate::MeshPass`]'s rig out of its push
/// constants, and it is forced rather than chosen. The terrain push block was
/// `mat4 64 + options 16 + camera_pos 16 = 96`, and the environment needs
/// **five more floats** — two fog `MAD` operands and a three-channel fog
/// colour. Neither pair splits: `mat4 + options + camera + light + fogParams +
/// fogColour` is **144 bytes** against a guaranteed `maxPushConstantsSize` of
/// **128**, so it fails pipeline-layout creation on a conforming floor device.
///
/// Two in-budget alternatives were considered and refused, because both make
/// one quantity live in two places — the drift
/// [`LightRig::key_colour`] refuses in as many words. Packing `fogParams` into
/// `options.zw` puts fog data inside a caller-supplied *control word*, where a
/// transposition compiles. Splitting the pair across a spare `.w` and the fog
/// colour's `.w` is worse: the two halves of one `MAD` then have to be kept in
/// step by hand.
///
/// # What it buys beyond fitting
///
/// [`TerrainLight::ambient`] gets a home: **both** constants travel, because
/// the block has room.
///
/// It is also the right **rate**: this is per map, and the push constants are
/// per draw. A 72-patch map was re-pushing the environment 72 times a frame.
#[derive(Debug, Clone, Copy, PartialEq, BufferContents)]
#[repr(C)]
pub struct TerrainEnv {
    /// [`TerrainLight::ambient`]. **The `N·L` composite's ambient**: the term
    /// the clamped sun is added to, and the one occlusion never attenuates.
    pub light_ambient: [f32; 4],
    /// [`TerrainLight::diffuse_plus_ambient`].
    ///
    /// **The two-constant lerp's second constant, UNREAD:** the `N·L` composite
    /// rebuilds the sum per pixel from [`TerrainEnv::sun_colour`] and
    /// [`TerrainEnv::light_ambient`], so nothing multiplies the albedo by this
    /// any more. It is kept because it is still correct.
    pub light_diffuse_plus_ambient: [f32; 4],
    /// `x` and `y` are the fog `MAD` operands, so `f = z_view * x + y` clamped
    /// to `0..=1`, with `1` = clear. `zw` are the **height haze**: `z = 1/d`,
    /// `w = top/d`, `z == 0` when it is not armed. `terrain.vert` carries the
    /// rule.
    ///
    /// `[0, 1, 0, 0]` is **fog disabled**: `f == 1` everywhere makes the blend
    /// a no-op with no branch. See
    /// `eden_assets::map::sky::HazeRecord::fog_params`, named in prose because
    /// it is not in the seam set.
    pub fog_params: [f32; 4],
    /// The map's haze colour in `rgb`; `w` the horizon it goes over to with
    /// distance ([`horizon_word`]), `0.0` for none.
    ///
    /// **Far away this must be the colour the sky shell's bottom rim is.** The game
    /// guarantees horizon continuity by construction — the shell fades to this
    /// and distant terrain fogs to this — so two sources for it is a visible
    /// seam. `eden_client::map_content::sky`
    /// hands the same `MapSky::haze_color` to this and to `SkyFrame`.
    pub fog_colour: [f32; 4],
    /// Where the lightmap array sits in the world: `xy` = the grid's origin,
    /// `zw` = **chunks per world unit** along each axis.
    ///
    /// `terrain.frag` turns a world position into a chunk-space coordinate
    /// with `(position.xy - origin) * per_unit`, whose integer part selects the
    /// array slice and whose fraction is the UV inside it. So this is
    /// `u = (X - chunkX0)/3072, v = (chunkY1 - Y)/3072`, at map scale and
    /// folded into one multiply-add.
    ///
    /// **The V flip is carried in the SIGN of `w`, not in the shader.** The game's
    /// grid rows run south (`ROW_STEP` is `-96` in Y), so a caller deriving
    /// `per_unit` from the same `GridPlacement` the mesh was built with gets a
    /// negative `w` and the flip for free. That is deliberate: the flip is a
    /// property of the placement, and a shader that flipped as well would
    /// double it, which lands the relief on the wrong half of the map and
    /// still looks like terrain.
    ///
    /// ⚠ **The sign is the CALLER's to get right.** `terrain.frag`'s
    /// `plate_coord` reads this. **No production caller computes `per_unit`**,
    /// and no test derives its sign from a `GridPlacement`. Both
    /// `with_lightmap` callers pass a literal `-1 / 3072`.
    ///
    /// `[0, 0, 0, 0]` with the fully-lit fallback bound is the no-map case —
    /// every position maps to slice 0's texel 0, which is 255.
    pub lightmap_placement: [f32; 4],
    /// `xy` = chunks across and down; `zw` unused and written `0.0`.
    ///
    /// What turns a chunk coordinate into an array slice index,
    /// `cy * x + cx` — the same row-major order
    /// [`crate::terrain::lightmap::bake_map`] lays the slices out in.
    /// `bake_map`'s half is asserted by
    /// `eden_render::terrain::lightmap::tests::the_slice_index_follows_the_world_grid`.
    /// **The shader's half is asserted**: `terrain.frag`'s
    /// `plate_coord` computes `chunk.y * grid.x + chunk.x` from this, and the
    /// two-chunk centroid check in `textured_map_picture.rs` is what would
    /// catch a transposed order — it picks chunks differing in BOTH axes for
    /// exactly that reason.
    pub lightmap_grid: [f32; 4],
    /// The `N·L` composite's sun: `rgb` = [`TerrainLight::sun_colour`], `w` =
    /// **the mod2x scale**, `1.0` or `2.0`.
    ///
    /// `w` rides here rather than in a member of its own because it is the
    /// other operand of the same multiply — the composite is `saturate(m2x ·
    /// albedo · (m2x > 1.5 ? s : saturate(s)))` — and a `vec4` with a free `w`
    /// beside a scalar that wants one is how a block grows two members where
    /// one would do.
    ///
    /// **`1.0` is the value that changes nothing**, not a "not uploaded"
    /// sentinel: it is the identity of both the multiply and the `> 1.5`
    /// predicate, so a caller that never sets it draws the un-doubled ground.
    /// Eden takes the plain default (zero does not mean *unset*). The value comes from
    /// `MapParameters::flags & 0x20` — [`TerrainEnv::with_mod2x`] owns that.
    pub sun_colour: [f32; 4],
    /// The `N·L` composite's sun direction: `xyz` =
    /// [`TerrainLight::sun_direction`], `w` unused and written `0.0`.
    ///
    /// Not normalised here. The shader normalises, and the vector is a unit
    /// `(cos a, 0, sin a)` to `f32` anyway; doing it on both sides would mean
    /// two places to disagree about a zero vector.
    pub sun_direction: [f32; 4],
}

/// The sky's horizon as the fog colour's `w` (OURS; `haze_colour.glsl`): a
/// byte a channel, plus 1. Exact in an `f32`; 0 stays free for "none".
#[must_use]
pub fn horizon_word(colour: [f32; 3]) -> f32 {
    let [r, g, b] = colour.map(|v| (v.clamp(0.0, 1.0) * 255.0).round());
    1.0 + r + 256.0 * g + 65_536.0 * b
}

/// What a fog of `colour` fades to far away: the horizon in its `w`
/// ([`horizon_word`]), else its one colour.
#[must_use]
pub fn far_haze([r, g, b, word]: [f32; 4]) -> [f32; 3] {
    if word <= 0.0 {
        return [r, g, b];
    }
    let code = word - 1.0;
    let blue = (code / 65_536.0).floor();
    let rest = code - blue * 65_536.0;
    let green = (rest / 256.0).floor();
    [rest - green * 256.0, green, blue].map(|v| v / 255.0)
}

impl TerrainEnv {
    /// A map with a light but **no fog**: `f = 1` everywhere, so the blend is
    /// a no-op and the terrain draws exactly as it did before fog existed.
    ///
    /// The fog colour is black and unread — with `f == 1` the mix never
    /// reaches it. Black rather than something plausible so that a fog colour
    /// which *is* read, because the params were filled and this was not,
    /// shows up as a dark horizon rather than as a slightly-off one.
    #[must_use]
    pub const fn unfogged(light: TerrainLight) -> Self {
        Self {
            light_ambient: light.ambient,
            light_diffuse_plus_ambient: light.diffuse_plus_ambient,
            fog_params: [0.0, 1.0, 0.0, 0.0],
            fog_colour: [0.0; 4],
            lightmap_placement: [0.0; 4],
            // 1x1: the fully-lit fallback array's own shape, so every world
            // position selects its single slice and reads full intensity.
            lightmap_grid: [1.0, 1.0, 0.0, 0.0],
            sun_colour: [
                light.sun_colour[0],
                light.sun_colour[1],
                light.sun_colour[2],
                // No mod2x until a caller reads the map's flag.
                1.0,
            ],
            sun_direction: [
                light.sun_direction[0],
                light.sun_direction[1],
                light.sun_direction[2],
                0.0,
            ],
        }
    }

    /// The map's light and its fog together.
    ///
    /// `fog_params` is `HazeRecord::fog_params`' four operands and `fog_colour`
    /// the same `haze_color` the sky shell is given — both as plain primitives,
    /// because neither `MapSky` nor `HazeRecord` may be named here.
    #[must_use]
    pub const fn new(light: TerrainLight, fog_params: [f32; 4], fog_colour: [f32; 3]) -> Self {
        Self {
            light_ambient: light.ambient,
            light_diffuse_plus_ambient: light.diffuse_plus_ambient,
            fog_params,
            fog_colour: [fog_colour[0], fog_colour[1], fog_colour[2], 0.0],
            lightmap_placement: [0.0; 4],
            // 1x1: the fully-lit fallback array's own shape, so every world
            // position selects its single slice and reads full intensity.
            lightmap_grid: [1.0, 1.0, 0.0, 0.0],
            sun_colour: [
                light.sun_colour[0],
                light.sun_colour[1],
                light.sun_colour[2],
                1.0,
            ],
            sun_direction: [
                light.sun_direction[0],
                light.sun_direction[1],
                light.sun_direction[2],
                0.0,
            ],
        }
    }

    /// The same environment with a lightmap placement.
    ///
    /// `origin` is the grid's world origin — `MapTerrain::origin`'s `xy`, the
    /// map rect's top-left — and `per_unit` is chunks per world unit along
    /// each axis, `1 / (cells_per_chunk * cell_size)` with the placement's own
    /// sign. Both come from the `GridPlacement` the mesh was built with; see
    /// [`TerrainEnv::lightmap_placement`] for why the sign is the caller's.
    #[must_use]
    pub const fn with_lightmap(
        mut self,
        origin: [f32; 2],
        per_unit: [f32; 2],
        chunks: [f32; 2],
    ) -> Self {
        self.lightmap_placement = [origin[0], origin[1], per_unit[0], per_unit[1]];
        self.lightmap_grid = [chunks[0], chunks[1], 0.0, 0.0];
        self
    }

    /// The same environment with `other`'s baked-plate
    /// placement ([`TerrainEnv::with_lightmap`]): a reloaded environment
    /// keeps the plate the map baked at load.
    #[must_use]
    pub const fn with_lightmap_of(mut self, other: &Self) -> Self {
        self.lightmap_placement = other.lightmap_placement;
        self.lightmap_grid = other.lightmap_grid;
        self
    }

    /// The same environment with the map's **mod2x** verdict.
    ///
    /// `true` where `MapParameters::flags & 0x20` is set, which means mod2x
    /// lighting. `eden_assets::map::metadata:: MapParameters::flags` is already
    /// normalised, so the caller passes the bit and nothing more.
    ///
    /// `eden-cli` reads `MapTerrain::mod2x` (`MapParameters::flags & 0x20`) and
    /// routes it through `map_frame::fog_environment`, so `sun_colour.w` carries a
    /// real verdict per map. `terrain.frag` takes it as its `m2x`, both as the
    /// outer multiply and as the `m2x > 1.5` predicate that decides whether the
    /// sum is clamped before the albedo or only after.
    #[must_use]
    pub const fn with_mod2x(mut self, mod2x: bool) -> Self {
        self.sun_colour[3] = if mod2x { 2.0 } else { 1.0 };
        self
    }

    /// The same environment under another `light` (the zone blend at this
    /// frame's look-at point): ambient and sun colour replaced; the fog, the
    /// lightmap placement, the mod2x scale and the map's one sun direction
    /// kept.
    #[must_use]
    pub const fn with_light(mut self, light: TerrainLight) -> Self {
        self.light_ambient = light.ambient;
        self.light_diffuse_plus_ambient = light.diffuse_plus_ambient;
        self.sun_colour[0] = light.sun_colour[0];
        self.sun_colour[1] = light.sun_colour[1];
        self.sun_colour[2] = light.sun_colour[2];
        self
    }

    /// The same environment with its light travelling along `direction`:
    /// Eden's Day and Night (`eden_client::day_night::light`). The props'
    /// rig and the sun shadow read it from here too.
    #[must_use]
    pub const fn with_sun_direction(mut self, direction: [f32; 3]) -> Self {
        self.sun_direction = [direction[0], direction[1], direction[2], 0.0];
        self
    }

    /// The environment a caller with no map draws with: [`TerrainLight::UNLIT`]
    /// and no fog.
    pub const UNLIT: Self = Self::unfogged(TerrainLight::UNLIT);
}

impl TerrainLight {
    /// **No map light has been supplied** — white, so the albedo reaches the
    /// screen unmodified.
    ///
    /// **This is Eden's, not the game's**, and it is the identity of the
    /// multiply rather than a plausible sun. Black was the other candidate and
    /// is worse: it renders as *"the terrain failed to load"*, which is a
    /// different fault with a different fix — the same argument as
    /// [`crate::compose::WindowUi`]'s identity-rather-than-zero default camera.
    ///
    /// **⚠ It is NOT a reliable discriminator in a picture, and saying so is
    /// the point.** `diffuse_plus_ambient` saturates at `1.0` per channel, so
    /// a map with a bright enough authored ambient and sun produces exactly
    /// this value legitimately — *"the terrain looks unlit"* and *"nobody
    /// called
    /// `WindowUi::set_terrain_environment`"*
    /// are therefore not separable by eye. What separates them is
    /// `the_map_light_reaching_the_shader_is_the_map_s_own` in
    /// `eden-client`'s `map_content::sky`, which asserts the constants against the
    /// decoded record, and *how many* retail maps saturate is unmeasured here.
    pub const UNLIT: Self = Self {
        ambient: [1.0; 4],
        diffuse_plus_ambient: [1.0; 4],
        // **The identity under the `N·L` composite too, and it is not `[1.0;
        // 3]`.** It sums `saturate(sunColour · ndl)` into `saturate(ambient)`, so
        // a white sun beside a white ambient is white PLUS white — a doubling
        // that reaches the screen as blown-out ground. A black sun leaves
        // `saturate(ambient) == 1`, which is the same unmodified albedo the
        // lerp's white pair gives. The two therefore agree on what "no map light"
        // looks like, which is the only way this constant stays one constant.
        sun_colour: [0.0; 3],
        // Straight up (`-Z`), so `ndl` is 1 on flat ground rather than 0. It is
        // unread while `sun_colour` is black, and it is a plausible direction
        // rather than a zero vector so that a shader normalising it cannot
        // divide by zero.
        sun_direction: [0.0, 0.0, 1.0],
    };
}

/// Builds the two terrain lighting constants.
///
/// Every input is already decoded by `eden-assets`: the two colours and their
/// intensities are one `Environment` tag-3 light record, and `sun_direction`
/// is the `(cos a, 0, sin a)` vector derived from the tag-8 defaults record's
/// sun angle. Nothing here needs a parser type, so nothing crosses the seam.
///
/// # Three things that are easy to get wrong
///
/// 1. **The colour triples are reversed on the way out.** Both inputs are
///    **BGR** — byte 0 is blue — and the constants are RGBA.
/// 2. **Only `sun_direction[2]` reaches the two-constant lerp's pair.** The
///    lerp multiplies the sun colour by `sun_intensity * dir.z` — a single
///    scalar, not `dot(N, L)`, so under it terrain receives a *flat* lit
///    colour. [`TerrainLight::sun_direction`] carries the whole vector for
///    the `N·L` composite, which *is* a `dot(N, L)`; the two are not in
///    conflict — the pair is kept beside that composite's inputs, unread.
/// 3. **Only the sum saturates.** `ambient` and [`TerrainLight::sun_colour`]
///    are both returned unclamped.
///
/// The association is `intensity * (channel / 255)`, not
/// `intensity * channel / 255`: the two differ in the last `f32` bit.
#[must_use]
pub fn terrain_light(
    sun_bgr: [u8; 3],
    sun_intensity: f32,
    ambient_bgr: [u8; 3],
    ambient_intensity: f32,
    sun_direction: [f32; 3],
) -> TerrainLight {
    // Only the direction's z component counts.
    let elevation = sun_direction.get(2).copied().unwrap_or(0.0);
    let sun_scale = sun_intensity * elevation;

    let mut ambient = [0.0_f32, 0.0, 0.0, 1.0];
    let mut sum = [0.0_f32, 0.0, 0.0, 1.0];
    let mut sun_colour = [0.0_f32; 3];
    for channel in 0..3 {
        // Component 0 takes colour byte 2: BGR in, RGB out.
        let byte = 2_usize.saturating_sub(channel);
        let amb = f32::from(ambient_bgr.get(byte).copied().unwrap_or(0)) / 255.0;
        let sun = f32::from(sun_bgr.get(byte).copied().unwrap_or(0)) / 255.0;
        let base = ambient_intensity * amb;
        // The clamp leaves a NaN untouched where `f32::min` would replace it,
        // so it is not written as `.min(1.0)`. Two roundings: the product to
        // f32, then the sum.
        #[allow(
            clippy::suboptimal_flops,
            reason = "the client rounds the product to f32 before the add"
        )]
        let mut lit = sun * sun_scale + base;
        if lit >= 1.0 {
            lit = 1.0;
        }
        if let Some(slot) = ambient.get_mut(channel) {
            *slot = base;
        }
        if let Some(slot) = sum.get_mut(channel) {
            *slot = lit;
        }
        // The `N·L` composite's sun: the intensity, and NOT the elevation
        // scale, and no clamp. `sun_scale` folds `elevation` in and is the
        // wrong operand here even though it is one multiply away.
        if let Some(slot) = sun_colour.get_mut(channel) {
            *slot = sun_intensity * sun;
        }
    }

    TerrainLight {
        ambient,
        diffuse_plus_ambient: sum,
        sun_colour,
        sun_direction,
    }
}

#[cfg(test)]
mod tests;
