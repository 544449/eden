//! The **light table every model carries**: the `0x1C`-stride records the
//! geometry chunk's `+0x30` count precedes.
//!
//! A game model does not only receive light, it *emits* it. The table sits
//! between the `0x54`-byte geometry header and the materials, one light per
//! record. Its count is [`super::GeometryHeader::lights_count`].
//!
//! # The three facts that decide the decode
//!
//! 1. **The record is the on-disk bytes, unmodified.** There is no per-record
//!    fixup.
//!
//! 2. **The type byte is inverted.** File `0` is an omni light and file `1` a
//!    directional one. See [`LightKind::from_raw`].
//!
//! 3. **`+0x10` is one vector read two ways**: a **direction** for a
//!    directional light and a **position** for an omni one, never both.
//!
//! # The layout, byte for byte
//!
//! | offset | width | field |
//! |---|---|---|
//! | `+0x00` | `u8` | raw type, remapped by [`LightKind::from_raw`] |
//! | `+0x01` | `u8[3]` | `Color3b` diffuse colour |
//! | `+0x04` | `f32` | intensity |
//! | `+0x08` | `f32` | attenuation, first argument |
//! | `+0x0C` | `f32` | attenuation, second — **`0.0` is a sentinel** |
//! | `+0x10` | `f32[3]` | direction *or* position, **model space** |
//!
//! **All 28 bytes are accounted for** — there is no unread field. What the
//! two attenuation floats *mean* is a separate question, below; where each byte
//! lives is not.
//!
//! **The colour and the intensity are one quantity, not two**: the light's
//! colour is `colour[i] * intensity / 255` per channel.
//! [`ModelLight::scaled_colour`] is that product, and is the only form this
//! module recommends.
//!
//! # What the two attenuation floats *are*
//!
//! Assumed: they are **radii**, not falloff coefficients. An absent pair means
//! `+INF`, an unbounded range.
//!
//! **The falloff law.** The term is `1/d` scaled by a per-light reference
//! constant, with a **hard** cutoff and no fade band, and the diffuse factor is
//! `max(N.L, 0)` with no wrap and no square. `eden_render::light` implements
//! exactly that.
//!
//! This module carries the pair in file order and **names neither** field:
//! which of the two is the cutoff and which the reference is settled by the
//! *consumer*.
//!
//! **A second value of exactly `0.0` is a sentinel**: the light has no range
//! limit. Decoding it as a radius of zero would extinguish every light that
//! uses it. [`ModelLight::attenuation`] is therefore `Option`, and `None` means
//! infinite.
//!
//! **Attenuation is omni-only.** This module does **not** reject a directional
//! record with a non-zero second value: the value is carried and
//! [`ModelLight::as_directional`] ignores it.
//!
//! # The intensity is a plain `f32`
//!
//! **GWCA documents `intensity = raw * 0.234375 - 30.0` for `MapLight`, and
//! that formula must NOT be applied here** — it belongs to the map light's
//! array, which is a **different struct that merely shares this one's `0x1C`
//! size**.
//!
//! **Negative intensities are real and are not a decode error**: a negative
//! light *subtracts*, which is a known way to fake occlusion. The renderer
//! clamps the accumulated sum at zero.
//!
//! # The colour bytes are B, G, R
//!
//! The record's order is `B, G, R`. The bytes are carried **as stored**;
//! consumers convert with [`crate::pregame::device_rgb`].
//!
//! # Parser obligations
//!
//! * **Minimum valid input.** Zero bytes. A header declaring a count of `0`
//!   consumes nothing, and the geometry chunk's own minimum
//!   ([`super::MIN_CHUNK_LEN`]) is unchanged by this table.
//!
//! * **Maximum induced allocation — the DECODED bound.** The count is a `u8`,
//!   so at most **255** records: `255 * 28 = 7 140` bytes **on disk** and
//!   `255 * size_of::<ModelLight>()` decoded, which
//!   `a_decoded_light_is_no_wider_than_the_documented_bound` pins at **no
//!   more than 32 bytes each — 8 160 bytes**. The decoded figure is the one
//!   that binds. The count is *also* run through
//!   [`eden_core::Cursor::bounded_count`] against the bytes actually remaining
//!   before the `Vec` is sized, so a header claiming 255 records over a 40-byte
//!   chunk allocates nothing.
//!
//! * **Truncation** is a hard [`MaterialError::Cursor`] and nothing partial
//!   is returned.
//!
//! * **Unknown version** is not this table's to answer: the chunk's version
//!   word is gated at [`super::GEOMETRY_VERSION`] before a byte of this table
//!   is read. An unknown *type byte* is a different thing and is **not** an
//!   error — see [`LightKind::from_raw`].
//!
//! * **Invalid offset**: there are none. The table is positional, immediately
//!   after the header, with a fixed stride and no offset field anywhere in
//!   it.
//!
//! # What the retail archive authors
//!
//! **Model lights are rare and they are all point lights.** A renderer with
//! only a directional path could consume *none* of them. Eden's therefore has
//! an omni path — `eden_render::light::rig_uniform_from_scene_with_omni` and
//! `mesh.frag`'s omni loop — and that is the path a lit game scene goes down.

use eden_core::Cursor;

use super::MaterialError;

/// Bytes of one light record.
pub const LIGHT_RECORD_LEN: usize = 0x1C;

/// The largest number of records a chunk can declare — the `+0x30` count is a
/// `u8`.
pub const MAX_LIGHTS: usize = u8::MAX as usize;

/// The light type, a two-valued enumeration: directional or omni.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LightKind {
    /// Directional: engine value `0`, **file byte `1`**.
    Directional,
    /// Omni: engine value `1`, **file byte `0`** and every byte from `2` up.
    Omni,
}

impl LightKind {
    /// The record's `+0x00` byte as the engine reads it.
    ///
    /// **The mapping is inverted, and that is the whole point of this
    /// function**: `0` selects omni and `1` selects directional.
    ///
    /// **A byte of `2` or more is not an error**: it reads as omni. Rejecting
    /// it here would refuse a file the game loads.
    #[must_use]
    pub fn from_raw(raw: u8) -> Self {
        match raw {
            1 => Self::Directional,
            // `0`, and the `>= 2` fallback: deliberately not a separate arm,
            // because writing it as one would invite someone to make it an
            // error.
            _ => Self::Omni,
        }
    }
}

/// What [`ModelLight::as_omni`] hands across the renderer seam:
/// `(model-space position, colour / 255, intensity, cutoff distance)`.
///
/// **An alias, not a type.** It exists so the signature reads and so
/// `clippy::type_complexity` is satisfied; it introduces no nominal type and
/// the renderer never names it. The seam still crosses as plain primitives,
/// which is the whole point — the seam set admits three types and a
/// light is not one of them.
pub type OmniPrimitives = ([f32; 3], [f32; 3], f32, Option<f32>);

/// One `0x1C` light record, decoded.
///
/// `PartialEq` but **not `Eq`**: three of the fields are `f32`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ModelLight {
    /// `+0x00`, after [`LightKind::from_raw`]'s remapping.
    pub kind: LightKind,
    /// `+0x01`, a `Color3b`. **Not the engine's colour** — see
    /// [`ModelLight::scaled_colour`].
    pub colour: [u8; 3],
    /// `+0x04`. It multiplies the colour.
    pub intensity: f32,
    /// `+0x08` and `+0x0C`, in file order and deliberately unnamed past that —
    /// see the module docs: they are assumed to be radii; the falloff law over
    /// them lives in `eden_render::light`, not here.
    ///
    /// `None` when `+0x0C` is exactly `0.0`. **`None` is unbounded range, not
    /// zero range.**
    pub attenuation: Option<[f32; 2]>,
    /// `+0x10`: the direction for a [`LightKind::Directional`] light, the
    /// position for a [`LightKind::Omni`] one — relative to the **transform
    /// that carries the light** (the record's bit-26 transform), not to the
    /// model.
    ///
    /// **Stored untransformed.** A direction takes the rotation of the carrying
    /// transform, upper `3x3` only, and is normalised at use. A **position
    /// takes the full `3x4`, translation included**. Placing the vector belongs
    /// to whoever places the model,
    /// `eden_assets::model::place_light_positions`; this is the file's number.
    pub vector: [f32; 3],
}

impl ModelLight {
    /// Reads one record, leaving `cur` just past it.
    ///
    /// # Errors
    ///
    /// [`MaterialError::Cursor`] on truncation.
    pub fn read(cur: &mut Cursor<'_>) -> Result<Self, MaterialError> {
        let raw_kind = cur.u8()?; // +0x00
        let colour = cur.array::<3>()?; // +0x01
        let intensity = cur.f32_le()?; // +0x04
        let atten_0 = cur.f32_le()?; // +0x08
        let atten_1 = cur.f32_le()?; // +0x0C
        let vector = [cur.f32_le()?, cur.f32_le()?, cur.f32_le()?]; // +0x10

        Ok(Self {
            kind: LightKind::from_raw(raw_kind),
            colour,
            intensity,
            // Bit-exact against zero: a tolerance here would silence lights
            // that are lit.
            attenuation: (atten_1 != 0.0).then_some([atten_0, atten_1]),
            vector,
        })
    }

    /// The light's colour: `colour * intensity / 255`, per channel.
    #[must_use]
    pub fn scaled_colour(&self) -> [f32; 3] {
        [
            f32::from(self.colour[0]) * self.intensity / 255.0,
            f32::from(self.colour[1]) * self.intensity / 255.0,
            f32::from(self.colour[2]) * self.intensity / 255.0,
        ]
    }

    /// This light as **plain primitives**, for the renderer's omni path:
    /// `(model-space position, colour / 255, intensity, cutoff distance)`.
    /// The colour keeps the record's byte order, B, G, R;
    /// [`crate::pregame::device_rgb`] gives the device's RGB.
    ///
    /// `None` for [`LightKind::Directional`].
    ///
    /// **This is the one that matters.** Every light record in the retail
    /// archive is omni, so [`ModelLight::as_directional`] is the path with no
    /// data behind it and this is the path a game scene actually takes.
    ///
    /// The cutoff is `None` for the unbounded light (the `0.0` sentinel); the
    /// renderer resolves that to finite numbers rather than letting an infinity
    /// reach a shader. Primitives and not a type, for the reason
    /// [`ModelLight::as_directional`] gives.
    #[must_use]
    pub fn as_omni(&self) -> Option<OmniPrimitives> {
        match self.kind {
            LightKind::Omni => Some((
                self.vector,
                [
                    f32::from(self.colour[0]) / 255.0,
                    f32::from(self.colour[1]) / 255.0,
                    f32::from(self.colour[2]) / 255.0,
                ],
                self.intensity,
                self.attenuation.map(|pair| pair[1]),
            )),
            LightKind::Directional => None,
        }
    }

    /// This light as **plain primitives**, for a renderer that has a
    /// directional path and no omni path: `(colour / 255, intensity,
    /// model-space direction)`.
    ///
    /// `None` for [`LightKind::Omni`], which is a *drop* and not a
    /// conversion — an omni light has a position, and there is no
    /// direction to invent for it.
    ///
    /// **Primitives and not a type, deliberately.** A light is not in the
    /// declared renderer seam set, so it crosses the
    /// way the pregame scene descriptor already crosses: as scalars and
    /// arrays, named by nothing. The colour is returned **unscaled** and
    /// paired with its intensity rather than pre-multiplied, because that is
    /// the shape the renderer's own directional-light record already has;
    /// [`ModelLight::scaled_colour`] is their product.
    #[must_use]
    pub fn as_directional(&self) -> Option<([f32; 3], f32, [f32; 3])> {
        match self.kind {
            LightKind::Directional => Some((
                [
                    f32::from(self.colour[0]) / 255.0,
                    f32::from(self.colour[1]) / 255.0,
                    f32::from(self.colour[2]) / 255.0,
                ],
                self.intensity,
                self.vector,
            )),
            LightKind::Omni => None,
        }
    }
}

/// Reads the whole table, leaving `cur` just past it.
///
/// `count` is [`super::GeometryHeader::lights_count`].
///
/// # Errors
///
/// [`MaterialError::Cursor`] if the chunk does not hold `count` records.
pub fn parse(cur: &mut Cursor<'_>, count: u8) -> Result<Vec<ModelLight>, MaterialError> {
    // Bound the count against the bytes that remain BEFORE sizing the `Vec`,
    // so a header claiming 255 records over a short chunk allocates nothing.
    let count = cur.bounded_count(usize::from(count), LIGHT_RECORD_LEN)?;
    let mut lights = Vec::with_capacity(count);
    for _ in 0..count {
        lights.push(ModelLight::read(cur)?);
    }
    Ok(lights)
}

#[cfg(test)]
mod tests {
    use super::{LIGHT_RECORD_LEN, LightKind, MAX_LIGHTS, ModelLight, parse};
    use eden_core::Cursor;

    /// The upper bound the module docs quote for the decoded allocation.
    const DECODED_LIGHT_MAX_LEN: usize = 32;

    /// The three vector components the fixture authors, as a named subject so
    /// the two assertions over it read the same number.
    const FIXTURE_VECTOR: [f32; 3] = [1.0, -2.0, 3.0];

    /// Element-wise, because a whole-array `f32` comparison is a lint here —
    /// and the values are exactly representable, so the epsilon is a formality
    /// rather than a tolerance.
    fn assert_vector(got: [f32; 3], want: [f32; 3]) {
        for (axis, (g, w)) in got.iter().zip(want.iter()).enumerate() {
            assert!((g - w).abs() < f32::EPSILON, "axis {axis}: {g} != {w}");
        }
    }

    /// A record with every field distinguishable from every other.
    fn record(raw_kind: u8, far: f32) -> [u8; LIGHT_RECORD_LEN] {
        let mut r = [0u8; LIGHT_RECORD_LEN];
        r[0x00] = raw_kind;
        r[0x01] = 10;
        r[0x02] = 20;
        r[0x03] = 30;
        r[0x04..0x08].copy_from_slice(&0.5f32.to_le_bytes());
        r[0x08..0x0C].copy_from_slice(&2.0f32.to_le_bytes());
        r[0x0C..0x10].copy_from_slice(&far.to_le_bytes());
        r[0x10..0x14].copy_from_slice(&1.0f32.to_le_bytes());
        r[0x14..0x18].copy_from_slice(&(-2.0f32).to_le_bytes());
        r[0x18..0x1C].copy_from_slice(&3.0f32.to_le_bytes());
        r
    }

    /// Catches any offset slip inside the record — each field carries a value
    /// no other field carries, so a swap is not a coincidence.
    #[test]
    fn every_field_lands_at_its_file_offset() {
        let bytes = record(1, 9.0);
        let mut cur = Cursor::new(&bytes);
        let light = ModelLight::read(&mut cur).expect("a full record");

        assert_eq!(light.kind, LightKind::Directional);
        assert_eq!(light.colour, [10, 20, 30]);
        assert!((light.intensity - 0.5).abs() < f32::EPSILON);
        assert_eq!(light.attenuation, Some([2.0, 9.0]));
        assert_vector(light.vector, FIXTURE_VECTOR);
        assert_eq!(cur.position(), LIGHT_RECORD_LEN, "the stride is 0x1C");
    }

    /// Fails if a future edit turns an out-of-range type byte into a
    /// `MaterialError`, which would refuse a model the game loads.
    #[test]
    fn a_type_byte_the_client_does_not_recognise_is_omni_and_not_an_error() {
        for raw in [2u8, 3, 127, 255] {
            assert_eq!(LightKind::from_raw(raw), LightKind::Omni, "raw {raw}");
        }
        let bytes = record(200, 0.0);
        let light = ModelLight::read(&mut Cursor::new(&bytes)).expect("still a valid record");
        assert_eq!(light.kind, LightKind::Omni);
    }

    /// Fails if the `0.0` sentinel is dropped and the far value is carried as a
    /// radius. Every light using it would then attenuate to nothing at zero
    /// distance — a black scene from a decode that read every byte correctly.
    #[test]
    fn a_zero_far_attenuation_decodes_as_unbounded_and_not_as_zero() {
        let unbounded = ModelLight::read(&mut Cursor::new(&record(0, 0.0))).expect("valid");
        assert_eq!(
            unbounded.attenuation, None,
            "0.0 is the client's skip, which leaves the constructor's +INF"
        );

        let bounded = ModelLight::read(&mut Cursor::new(&record(0, 1e-9))).expect("valid");
        assert_eq!(
            bounded.attenuation,
            Some([2.0, 1e-9]),
            "the client's test is exact, so a tiny non-zero far value is real"
        );
    }

    /// Fails if `as_directional` ever manufactures a direction for an omni
    /// light — which would put a point light's *position* into the renderer's
    /// direction slot, where it would be normalised and shade the model from a
    /// plausible, wrong angle.
    #[test]
    fn an_omni_light_yields_no_direction_and_a_directional_one_yields_its_own() {
        let omni = ModelLight::read(&mut Cursor::new(&record(0, 0.0))).expect("valid");
        assert_eq!(omni.as_directional(), None);

        let directional = ModelLight::read(&mut Cursor::new(&record(1, 0.0))).expect("valid");
        let (colour, intensity, direction) = directional.as_directional().expect("directional");
        assert!((colour[0] - 10.0 / 255.0).abs() < f32::EPSILON);
        assert!((intensity - 0.5).abs() < f32::EPSILON);
        assert_vector(direction, FIXTURE_VECTOR);
    }

    /// The omni seam carries position, colour, intensity and the cutoff, and
    /// drops a directional light.
    ///
    /// Fails if `as_omni` ever hands back the attenuation pair's FIRST float as
    /// the cutoff. The two are `[near-ish, far]` in file order, and the shader
    /// gates on the **second**; taking the first would cut every light off at a
    /// fraction of its true radius and look like an over-dark scene rather than
    /// an error.
    #[test]
    fn the_omni_seam_carries_the_cutoff_and_not_the_near_value() {
        let directional = ModelLight::read(&mut Cursor::new(&record(1, 9.0))).expect("valid");
        assert_eq!(directional.as_omni(), None);

        let light = ModelLight::read(&mut Cursor::new(&record(0, 9.0))).expect("valid");
        let (position, colour, intensity, cutoff) = light.as_omni().expect("omni");
        assert_vector(position, FIXTURE_VECTOR);
        assert!((colour[2] - 30.0 / 255.0).abs() < f32::EPSILON);
        assert!((intensity - 0.5).abs() < f32::EPSILON);
        assert_eq!(
            cutoff,
            Some(9.0),
            "the cutoff is the SECOND attenuation float, not the first (2.0)"
        );

        // And the unbounded record yields no cutoff at all rather than 0.0.
        let unbounded = ModelLight::read(&mut Cursor::new(&record(0, 0.0))).expect("valid");
        assert_eq!(unbounded.as_omni().expect("omni").3, None);
    }

    /// The colour and the intensity are one quantity.
    ///
    /// Fails if `scaled_colour` stops matching `colour * intensity / 255` — for
    /// instance by clamping, or by dividing before multiplying in a way that
    /// changes the result.
    #[test]
    fn the_scaled_colour_is_the_clients_own_product() {
        let light = ModelLight::read(&mut Cursor::new(&record(1, 0.0))).expect("valid");
        let scaled = light.scaled_colour();
        for (axis, raw) in [10.0f32, 20.0, 30.0].into_iter().enumerate() {
            let want = raw * 0.5 / 255.0;
            assert!(
                (scaled[axis] - want).abs() < 1e-7,
                "channel {axis}: {} != {want}",
                scaled[axis]
            );
        }
    }

    /// A header count that outruns the chunk — the malformed-input case.
    /// Nothing partial may come back, and nothing may be allocated for records
    /// that are not there.
    #[test]
    fn a_truncated_table_is_an_error_and_returns_nothing_partial() {
        let bytes = vec![0u8; LIGHT_RECORD_LEN * 2 - 1];
        assert!(parse(&mut Cursor::new(&bytes), 2).is_err());

        // And the extreme: a full-count header over a chunk that holds one
        // record. `bounded_count` must refuse before the `Vec` is sized.
        let one = vec![0u8; LIGHT_RECORD_LEN];
        assert!(parse(&mut Cursor::new(&one), 255).is_err());
    }

    /// A zero count must consume nothing at all — if it consumed a stride,
    /// every material offset after it would shift by 28 bytes.
    #[test]
    fn a_zero_count_consumes_no_bytes() {
        let bytes = [0u8; 8];
        let mut cur = Cursor::new(&bytes);
        assert_eq!(parse(&mut cur, 0).expect("valid"), Vec::new());
        assert_eq!(cur.position(), 0);
    }

    /// The anti-drift guard on the **decoded** allocation bound the module
    /// docs quote.
    ///
    /// Fails the day a field is added to [`ModelLight`] and the documented
    /// ceiling of `255 * 32 = 8 160` bytes silently stops being true. Written
    /// as `<=` rather than `==` because `repr(Rust)` layout is not a stable
    /// promise, and an assertion on the exact size would fail on a compiler
    /// change rather than on a code change.
    #[test]
    fn a_decoded_light_is_no_wider_than_the_documented_bound() {
        assert!(
            size_of::<ModelLight>() <= DECODED_LIGHT_MAX_LEN,
            "a decoded light is {} bytes, past the documented {DECODED_LIGHT_MAX_LEN}",
            size_of::<ModelLight>()
        );
        assert_eq!(MAX_LIGHTS * DECODED_LIGHT_MAX_LEN, 8_160);
    }
}
