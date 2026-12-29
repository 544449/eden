//! The small typed values both material dialects decode into, and the four
//! lookup tables applied while decoding them.

use super::MaterialError;

/// Draw-order bands, `SORT_TABLE[b1 & 0x7F]`, 11 entries.
///
/// Note `[0]` is `0` — the same default sort the out-of-range fallback produces
/// — so a raw byte of `0` and a raw byte of `>= 11` are indistinguishable after
/// resolution.
pub const SORT_TABLE: [u8; 11] = [0, 1, 2, 3, 4, 5, 5, 5, 11, 11, 15];

/// The 13-entry map applied to the layered dialect's per-layer array 4.
///
/// The mapped values are the material's texture ops, the ops the blend table is
/// indexed by — see [`RawOpCode`].
pub const ARRAY4_TABLE: [u32; 13] = [0, 3, 4, 5, 7, 8, 13, 14, 1, 2, 9, 10, 6];

/// The three generated coordinate sources, the identity `{-1, -2, -3}`.
///
/// It exists *only* to range-check: a source `<= -4` is refused rather than
/// becoming a silent out-of-domain value.
pub const GENERATED_COORDS: [i8; 3] = [-1, -2, -3];

/// The 7-entry combine-op map. Both dialects use this one table for their
/// optional per-layer op byte.
pub const COMBINE_TABLE: [u8; 7] = [6, 0, 1, 2, 3, 4, 5];

/// The op substituted wherever a combine op is absent or folded:
/// the constant every layer gets when the header's op selector is `0`, the
/// `>= 7` catch-all, and the op-5 downgrade.
pub const COMBINE_DEFAULT: u8 = 6;

/// A resolved draw-order bucket, `1..=16` of 17 bands.
///
/// **This is a draw-order bucket and nothing else.** It does not select a
/// blend equation.
///
/// Band `0` (the default sort) is not representable here: it is the
/// *unresolved* value, produced both by a raw byte of `0` and by any raw byte
/// whose low 7 bits are `>= 11`, so a decoded material carries
/// `Option<SortBand>` and `None` means "unresolved".
/// Eden does not resolve it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct SortBand(u8);

impl SortBand {
    /// One past the last legal band.
    ///
    /// Every sort order is below `0x11`.
    pub const COUNT: u8 = 17;

    /// Wraps a resolved band. `None` for `0` (unresolved) and for anything `>=
    /// 17`.
    #[must_use]
    pub const fn new(raw: u8) -> Option<Self> {
        if raw >= 1 && raw < Self::COUNT {
            Some(Self(raw))
        } else {
            None
        }
    }

    /// Resolves a layered material's raw sort byte through [`SORT_TABLE`]:
    /// mask to 7 bits, index the table when the result is `< 11`, otherwise the
    /// default sort.
    #[must_use]
    pub fn resolve(raw: u8) -> Option<Self> {
        let n = raw & 0x7F;
        let band = SORT_TABLE.get(usize::from(n)).copied().unwrap_or(0);
        Self::new(band)
    }

    /// The band index.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// Bands 12/13/14 carry stencil operations, not blending.
    ///
    /// The *purpose* is assumed. The practical consequence is that these three
    /// bands do not blend.
    #[must_use]
    pub const fn is_stencil(self) -> bool {
        matches!(self.0, 12..=14)
    }
}

/// A per-layer texture index: 7 bits of index plus one flag bit.
///
/// The flag bit is not decoration — the layered and binary parsers both
/// consult it when folding combine op `5` (see [`CombineOp::decode`]), which
/// is the one genuine cross-array dependency in the per-layer data.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TextureIndex {
    /// `raw & 0x7F`. In the layered dialect this indexes the model's
    /// `0x0FA5` string table and is bounds-checked against its entry count;
    /// in the binary dialect it is stored unchecked.
    pub index: u8,
    /// `raw & 0x80`.
    pub flagged: bool,
}

impl TextureIndex {
    /// Splits a raw texture byte.
    #[must_use]
    pub const fn decode(raw: u8) -> Self {
        Self {
            index: raw & 0x7F,
            flagged: raw & 0x80 != 0,
        }
    }
}

/// Per-layer texture-coordinate source — the layered dialect's array 2.
///
/// The domain's negative half is closed at three values. The non-negative half
/// is **not** checked: it is likely capped at 8 by the FVF texcoord limit, but
/// that cap belongs elsewhere.
/// **The binary dialect cannot express this field at all.** That is a
/// format-level capability difference, not a gap in the reading.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TexCoordSource {
    /// `-3`: a generated coordinate, assumed to be the camera-space reflection
    /// vector; the generator itself is not known.
    Generated3,
    /// `-2`: a generated coordinate (assumed: camera-space normal).
    Generated2,
    /// `-1`: a generated coordinate (assumed: camera-space position).
    Generated1,
    /// `>= 0`: the mesh's own UV set at this index.
    UvSet(u8),
}

impl TexCoordSource {
    /// Decodes one `i8` from array 2. `None` is `raw <= -4`, which is refused.
    #[must_use]
    pub const fn decode(raw: i8) -> Option<Self> {
        match raw {
            -3 => Some(Self::Generated3),
            -2 => Some(Self::Generated2),
            -1 => Some(Self::Generated1),
            #[expect(
                clippy::cast_sign_loss,
                reason = "the arm is reachable only for raw >= 0, where the cast is exact"
            )]
            0.. => Some(Self::UvSet(raw as u8)),
            _ => None,
        }
    }

    /// Whether this is a generated coordinate rather than a mesh UV set.
    ///
    /// The cross-array invariant and model flag `0x8` key on this.
    #[must_use]
    pub const fn is_generated(self) -> bool {
        !matches!(self, Self::UvSet(_))
    }
}

/// The layered dialect's per-layer array 4, mapped through [`ARRAY4_TABLE`].
///
/// This is the per-layer texture-stage op the blend table is indexed by
/// ([`super::blend`](fn@super::blend)).
///
/// **A newtype, deliberately not an enum.** Naming thirteen variants would put
/// a plausible name on each op, and a plausible name easily becomes a
/// load-bearing classifier.
/// Keeping it a newtype keeps the decision visible instead of hiding it behind
/// a bare `u32`.
///
/// **Equality and hashing are on the stored byte, not only the mapped
/// value**: raw 13, 14 and `0xFF` all map to `0` and are three unequal
/// codes, and so is any [`super::layered::LayeredLayer`] holding them. That
/// is deliberate: [`Self::raw`] is observable, so two codes that map alike
/// stay distinguishable.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct RawOpCode(u32);

/// [`RawOpCode`] keeps the stored byte above the mapped value (every table
/// value is below 15), so a decoded layer stays its pinned width.
const RAW_SHIFT: u32 = 8;
/// The mapped value's bits.
const MAPPED_MASK: u32 = 0xFF;

impl RawOpCode {
    /// Maps a raw byte through [`ARRAY4_TABLE`]; `>= 13` yields `0`.
    #[must_use]
    pub fn decode(raw: u8) -> Self {
        let mapped = ARRAY4_TABLE
            .get(usize::from(raw))
            .copied()
            .unwrap_or_default();
        Self((u32::from(raw) << RAW_SHIFT) | (mapped & MAPPED_MASK))
    }

    /// The mapped value.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0 & MAPPED_MASK
    }

    /// The byte as stored, the array read unmapped.
    #[must_use]
    pub const fn raw(self) -> u8 {
        #[expect(clippy::cast_possible_truncation, reason = "decode stores a u8 there")]
        {
            (self.0 >> RAW_SHIFT) as u8
        }
    }
}

/// A per-layer combine op — the optional array 6 in the layered dialect, the
/// optional array 3 in the binary one. **Identical code, table and folding
/// rules in both.**
///
/// The value set is closed at `0..=6` by [`COMBINE_TABLE`] plus the `>= 7`
/// fold. The seven values have no names, so this is a bounded integer with a
/// flag, not an enum.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct CombineOp {
    /// `COMBINE_TABLE[raw & 0x1F]`, always `0..=6`.
    pub value: u8,
    /// The raw byte's `0x20` bit, which the stored op keeps.
    ///
    /// It is cleared by both folds, so `value == 6` from a fold never carries
    /// it. This bit puts array 6 *outside* the 24-row blend table's domain.
    pub high_bit: bool,
}

impl CombineOp {
    /// The op every layer gets when the header's selector is `0` and the op
    /// byte array is absent from the file.
    pub const DEFAULT: Self = Self {
        value: COMBINE_DEFAULT,
        high_bit: false,
    };

    /// Decodes one op byte.
    ///
    /// `texture_raw` is the *same layer's* raw byte from the texture-index
    /// array. It is needed because the last rule is a genuine
    /// cross-array dependency: op `5` is downgraded to [`COMBINE_DEFAULT`]
    /// unless that byte's `0x80` bit is set. Passing the wrong layer's byte
    /// silently produces the wrong op, which is why this takes the byte
    /// rather than reading it from anywhere.
    #[must_use]
    pub fn decode(raw: u8, texture_raw: u8) -> Self {
        let n = raw & 0x1F;
        if n == 5 && texture_raw & 0x80 == 0 {
            return Self::DEFAULT;
        }
        match COMBINE_TABLE.get(usize::from(n)) {
            Some(&value) => Self {
                value,
                high_bit: raw & 0x20 != 0,
            },
            None => Self::DEFAULT,
        }
    }
}

/// A layered material's pixel-shader id, record byte 6.
///
/// `8` is not a value: it is refused, as
/// [`MaterialError::ReservedPixelShader`]. No other value is validated.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PixelShaderId(u8);

impl PixelShaderId {
    /// The one id that is refused.
    pub const RESERVED: u8 = 8;

    /// Wraps a raw byte; `None` for [`PixelShaderId::RESERVED`].
    #[must_use]
    pub const fn new(raw: u8) -> Option<Self> {
        if raw == Self::RESERVED {
            None
        } else {
            Some(Self(raw))
        }
    }

    /// The raw id.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// Geometry-chunk header `+0x20`: whether the optional per-layer op byte
/// array is present in **both** dialects.
///
/// **The field is a range-checked boolean, not a version.** It must be `<= 7`
/// and is only read as `!= 0`. So `1..=7` are one kind, not several, and Eden
/// accepts the whole range.
///
/// Retail authors `0`, `1`, `2` and `3` only — never `4..=7`
/// (`tests/real_material_selector.rs`). Refusing `4..=7` would still be wrong.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct OpSelector(u32);

impl OpSelector {
    /// The largest accepted value; above it the chunk is rejected.
    pub const MAX: u32 = 7;

    /// Validates the header field.
    ///
    /// # Errors
    ///
    /// [`MaterialError::InvalidOpSelector`] for `> 7`. Everything in range is
    /// accepted, because everything in range behaves the same.
    pub const fn new(raw: u32) -> Result<Self, MaterialError> {
        if raw <= Self::MAX {
            Ok(Self(raw))
        } else {
            Err(MaterialError::InvalidOpSelector { selector: raw })
        }
    }

    /// Whether the per-layer op byte array is present in the file.
    #[must_use]
    pub const fn has_op_bytes(self) -> bool {
        self.0 != 0
    }

    /// The raw field.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_resolution_folds_both_default_cases_to_none() {
        // Raw 0 indexes SORT_TABLE[0] == 0; raw >= 11 takes the fallback.
        // Both are GR_SORT_DEFAULT and neither is a band.
        assert_eq!(SortBand::resolve(0), None);
        assert_eq!(SortBand::resolve(11), None);
        assert_eq!(SortBand::resolve(0xFF), None);
        // The top bit is masked off before the lookup, so 0x80 | n == n.
        assert_eq!(SortBand::resolve(0x88), SortBand::resolve(8));
        assert_eq!(SortBand::resolve(8).map(SortBand::get), Some(11));
        assert_eq!(SortBand::resolve(10).map(SortBand::get), Some(15));
    }

    #[test]
    fn only_bands_twelve_to_fourteen_are_stencil() {
        for raw in 0..=u8::MAX {
            let Some(band) = SortBand::new(raw) else {
                continue;
            };
            assert_eq!(band.is_stencil(), matches!(raw, 12..=14));
        }
    }

    #[test]
    fn sort_band_rejects_zero_and_seventeen() {
        assert_eq!(SortBand::new(0), None);
        assert_eq!(SortBand::new(17), None);
        assert!(SortBand::new(1).is_some());
        assert!(SortBand::new(16).is_some());
    }

    #[test]
    fn texcoord_domain_stops_at_minus_three() {
        assert_eq!(TexCoordSource::decode(-3), Some(TexCoordSource::Generated3));
        assert_eq!(TexCoordSource::decode(-4), None);
        assert_eq!(TexCoordSource::decode(i8::MIN), None);
        assert_eq!(TexCoordSource::decode(0), Some(TexCoordSource::UvSet(0)));
        assert_eq!(
            TexCoordSource::decode(i8::MAX),
            Some(TexCoordSource::UvSet(127))
        );
        assert!(TexCoordSource::decode(-1).is_some_and(TexCoordSource::is_generated));
        assert!(!TexCoordSource::decode(7).is_some_and(TexCoordSource::is_generated));
    }

    #[test]
    fn combine_op_folds_five_without_the_texture_flag_bit() {
        // n == 5 maps to COMBINE_TABLE[5] == 4, but only when the layer's
        // texture byte carries 0x80. This is the cross-array dependency.
        assert_eq!(CombineOp::decode(5, 0x80).value, 4);
        assert_eq!(CombineOp::decode(5, 0x00), CombineOp::DEFAULT);
        // The fold clears the 0x20 bit too, because it assigns 6 outright
        // rather than masking.
        assert_eq!(CombineOp::decode(0x25, 0x00), CombineOp::DEFAULT);
        assert!(CombineOp::decode(0x25, 0x80).high_bit);
    }

    #[test]
    fn combine_op_catch_all_covers_every_byte() {
        for raw in 0..=u8::MAX {
            for texture_raw in [0x00u8, 0x80] {
                let op = CombineOp::decode(raw, texture_raw);
                assert!(op.value <= 6, "raw {raw:#04x} produced {}", op.value);
                if raw & 0x1F >= 7 {
                    assert_eq!(op, CombineOp::DEFAULT, "raw {raw:#04x}");
                }
            }
        }
    }

    #[test]
    fn array_four_maps_thirteen_values_and_folds_the_rest_to_zero() {
        assert_eq!(RawOpCode::decode(6).get(), 13);
        assert_eq!(RawOpCode::decode(7).get(), 14);
        assert_eq!(RawOpCode::decode(12).get(), 6);
        assert_eq!(RawOpCode::decode(13).get(), 0);
        assert_eq!(RawOpCode::decode(u8::MAX).get(), 0);
    }

    /// **A code's identity is its stored byte**: raw 13, 14 and `0xFF` all
    /// map to 0 yet stay unequal, because `raw()` tells them apart. Fails on equality by
    /// `get()` alone.
    #[test]
    fn codes_that_map_alike_keep_their_stored_byte() {
        let codes = [13_u8, 14, 0xFF].map(RawOpCode::decode);
        for (i, a) in codes.iter().enumerate() {
            assert_eq!(a.get(), 0);
            for b in codes.iter().skip(i).skip(1) {
                assert_ne!(a, b, "{:#04x} vs {:#04x}", a.raw(), b.raw());
            }
        }
        assert_eq!(codes.map(RawOpCode::raw), [13, 14, 0xFF]);
        assert_eq!(RawOpCode::decode(13), RawOpCode::decode(13));
    }

    #[test]
    fn pixel_shader_eight_is_the_only_refused_id() {
        for raw in 0..=u8::MAX {
            assert_eq!(PixelShaderId::new(raw).is_none(), raw == 8);
        }
    }

    #[test]
    fn texture_index_splits_seven_bits_from_the_flag() {
        assert_eq!(
            TextureIndex::decode(0x83),
            TextureIndex {
                index: 3,
                flagged: true
            }
        );
        assert_eq!(
            TextureIndex::decode(0x03),
            TextureIndex {
                index: 3,
                flagged: false
            }
        );
    }
}
