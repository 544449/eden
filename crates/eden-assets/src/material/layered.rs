//! The **layered** (`uts0`) material dialect — as the client reads it.
//!
//! About 10 % of prop materials. It is the richer of the two: it is the only
//! dialect that can express a generated texture coordinate or a texgen matrix
//! index, and the only one carrying the 13-entry [`RawOpCode`] array.
//!
//! Its shape is the easy one. Every section is fixed-stride and every count is
//! a single byte, so the client computes the whole section's span with one
//! multiply-add and bounds-checks it **before reading a single byte**. This
//! module does the same: [`parse`] windows the section first, so no read here
//! can leave it even if a later field lies.

use eden_core::Cursor;

use super::flags::{MaterialFlags, TexFlags};
use super::types::{CombineOp, PixelShaderId, RawOpCode, SortBand, TexCoordSource, TextureIndex};
use super::{GeometryHeader, MaterialError};

/// On-disk size of a layered material record.
pub const MATERIAL_RECORD_LEN: usize = 8;

/// On-disk bytes per layer across arrays 1..=5, before the optional op byte:
/// `u16 + i8 + u32 + u8 + u8`.
pub const LAYER_BYTES_BASE: usize = 9;

/// The extra byte per layer contributed by array 6, present only when the
/// header's op selector is non-zero.
pub const LAYER_BYTES_OP: usize = 1;

/// One layered material: an 8-byte record naming a contiguous run of layers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LayeredMaterial {
    /// Record byte 0, decoded. [`MaterialFlags::word1`]'s bit `1` is already
    /// folded in where this material's layers demanded it.
    pub flags: MaterialFlags,
    /// Record byte 1 resolved through the sort table. `None` is
    /// the client's default — see [`SortBand`], and note it covers *both* a raw
    /// byte of `0` and a raw byte whose low 7 bits are `>= 11`.
    pub sort_band: Option<SortBand>,
    /// Record byte 1, unresolved. Kept because [`LayeredMaterial::sort_band`]
    /// is lossy in two directions at once.
    pub sort_raw: u8,
    /// Record bytes 2..6 as a little-endian `u32`. **No consumer is known.**
    pub unknown_word: u32,
    /// Record byte 6.
    pub pixel_shader: PixelShaderId,
    /// Index of this material's first layer in [`LayeredMaterials::layers`].
    pub layer_start: u32,
    /// Record byte 7: how many layers this material owns. The per-material
    /// counts are contiguous and sum to the header's declared total, which
    /// the client checks and so does [`parse`].
    pub layer_count: u8,
}

/// One layered layer, gathered from the six parallel arrays.
///
/// The arrays are laid out consecutively on disk, **not** interleaved; this
/// record is the gather, and the gather is the parse.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LayeredLayer {
    /// Array 1, `u16` → [`TexFlags::decode`].
    pub tex_flags: TexFlags,
    /// Array 2, `i8` → the texcoord source.
    pub tex_coord: TexCoordSource,
    /// Array 3, `u32` — the texgen matrix index. Constrained by the
    /// cross-array invariant; see
    /// [`MaterialError::TexGenOnGeneratedCoord`].
    pub tex_transform: u32,
    /// Array 4, `u8` → the 13-entry table: the layer's texture op.
    pub raw_op: RawOpCode,
    /// Array 5, `u8`. Its `index` addresses the model's `0x0FA5` string
    /// table; its `flagged` bit feeds array 6's op-5 fold.
    pub texture: TextureIndex,
    /// Array 6, `u8`, or [`CombineOp::DEFAULT`] when the header's op selector
    /// is `0` and the array is absent from the file.
    pub combine: CombineOp,
}

/// The layered dialect's whole contribution to a geometry chunk.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct LayeredMaterials {
    /// Materials in file order.
    pub materials: Vec<LayeredMaterial>,
    /// All layers of all materials, concatenated in file order. A material's
    /// own run is [`LayeredMaterials::layers_of`].
    pub layers: Vec<LayeredLayer>,
}

impl LayeredMaterials {
    /// The layers belonging to `material`.
    ///
    /// Never panics and never returns a partial run: [`parse`] has already
    /// proved every range is in bounds by checking the client's own
    /// sum-equals-declared invariant.
    #[must_use]
    pub fn layers_of(&self, material: &LayeredMaterial) -> &[LayeredLayer] {
        layer_run(&self.layers, material)
    }
}

/// Total on-disk bytes the layered section occupies, or `None` on overflow.
///
/// This is the client's own precheck, `materials*8 + layers*9 + (selector != 0
/// ? layers : 0)`, and it is computed before any allocation is sized. With the
/// header's own bounds (`<= 254` materials, `<= 127` layers) it can never
/// exceed 3 302 bytes.
#[must_use]
pub fn section_len(material_count: u8, layer_count: u8, has_op_bytes: bool) -> Option<usize> {
    let per_layer = if has_op_bytes {
        LAYER_BYTES_BASE.checked_add(LAYER_BYTES_OP)?
    } else {
        LAYER_BYTES_BASE
    };
    usize::from(material_count)
        .checked_mul(MATERIAL_RECORD_LEN)?
        .checked_add(usize::from(layer_count).checked_mul(per_layer)?)
}

/// Parses the layered section, advancing `cur` past it.
///
/// `texture_name_count` is the entry count of the model's `0x0FA5` string
/// table — see [`super::MaterialSection::parse`] for why it is a parameter.
/// `model_flags` accumulates the bits this parse contributes; the layered
/// parser sets bit `0x8`.
///
/// **A zero material count consumes nothing**, exactly as the client does: it
/// returns success before touching the cursor, so a header declaring layers
/// but no materials leaves those layer bytes to whatever section follows.
///
/// **[`section_len`] is checked before the layer-count sum**, so a header
/// declaring *more* layers than the records claim fails as a truncation
/// rather than as [`MaterialError::LayerCountMismatch`]. That is the client's
/// order too — its span precheck runs before its material loop — and the
/// distinction only decides which error a doubly-bad chunk reports.
///
/// # Errors
///
/// Any of [`MaterialError`]'s layered variants, or [`MaterialError::Cursor`]
/// if the section does not fit in what remains.
pub fn parse(
    cur: &mut Cursor<'_>,
    header: &GeometryHeader,
    texture_name_count: u32,
    model_flags: &mut u32,
) -> Result<LayeredMaterials, MaterialError> {
    let material_count = header.layered_material_count;
    if material_count == 0 {
        return Ok(LayeredMaterials::default());
    }
    let layer_count = header.layered_layer_count;
    let has_op_bytes = header.op_selector.has_op_bytes();

    let len = section_len(material_count, layer_count, has_op_bytes)
        .ok_or(MaterialError::SectionSizeOverflow)?;
    // Window first: every read below is then structurally unable to leave the
    // span the header declared, whatever a later field says.
    let mut sec = cur.window(cur.position(), len)?;
    cur.skip(len)?;

    let mut materials = read_materials(&mut sec, material_count, layer_count)?;
    let layers = read_layers(&mut sec, layer_count, has_op_bytes, texture_name_count)?;
    fold_layer_flags(&mut materials, &layers);
    check_texgen_invariant(&layers, model_flags)?;

    Ok(LayeredMaterials { materials, layers })
}

/// Reads the `material_count` 8-byte records and checks the client's own
/// integrity constraint: the per-material layer counts must sum to the
/// header's declared total.
fn read_materials(
    sec: &mut Cursor<'_>,
    material_count: u8,
    declared_layers: u8,
) -> Result<Vec<LayeredMaterial>, MaterialError> {
    let count = sec.bounded_count(usize::from(material_count), MATERIAL_RECORD_LEN)?;
    let mut materials = Vec::with_capacity(count);
    let mut summed: u32 = 0;

    for index in 0..material_count {
        let b0 = sec.u8()?;
        let sort_raw = sec.u8()?;
        let unknown_word = sec.u32_le()?;
        let shader_raw = sec.u8()?;
        let layer_count = sec.u8()?;

        let pixel_shader =
            PixelShaderId::new(shader_raw).ok_or(MaterialError::ReservedPixelShader { index })?;
        materials.push(LayeredMaterial {
            flags: MaterialFlags::decode(b0),
            sort_band: SortBand::resolve(sort_raw),
            sort_raw,
            unknown_word,
            pixel_shader,
            layer_start: summed,
            layer_count,
        });
        // `material_count <= 254` and each addend is a byte, so the running
        // total cannot exceed 64 770 and this cannot wrap; the saturate is
        // here so that the arithmetic is total rather than conditionally so.
        summed = summed.saturating_add(u32::from(layer_count));
    }

    if summed != u32::from(declared_layers) {
        return Err(MaterialError::LayerCountMismatch {
            summed,
            declared: u32::from(declared_layers),
        });
    }
    Ok(materials)
}

/// Reads the six parallel per-layer arrays and gathers them into records.
///
/// They are read into temporaries first because the checks are cross-array:
/// array 6's op depends on array 5's flag bit, and array 5's bound check
/// depends on array 1's flags. Each temporary is at most 127 elements — the
/// header caps the layer count at `0x7F` — so the gather costs nothing worth
/// avoiding.
fn read_layers(
    sec: &mut Cursor<'_>,
    layer_count: u8,
    has_op_bytes: bool,
    texture_name_count: u32,
) -> Result<Vec<LayeredLayer>, MaterialError> {
    let n = usize::from(layer_count);

    let mut tex_flags = Vec::with_capacity(sec.bounded_count(n, 2)?);
    for _ in 0..n {
        tex_flags.push(TexFlags::decode(sec.u16_le()?));
    }

    let mut tex_coords = Vec::with_capacity(sec.bounded_count(n, 1)?);
    for layer in 0..layer_count {
        let raw = sec.i8()?;
        tex_coords.push(
            TexCoordSource::decode(raw).ok_or(MaterialError::TexCoordOutOfDomain { layer, raw })?,
        );
    }

    let mut tex_transforms = Vec::with_capacity(sec.bounded_count(n, 4)?);
    for _ in 0..n {
        tex_transforms.push(sec.u32_le()?);
    }

    let mut raw_ops = Vec::with_capacity(sec.bounded_count(n, 1)?);
    for _ in 0..n {
        raw_ops.push(RawOpCode::decode(sec.u8()?));
    }

    // Array 5 carries the client's one *parse failure* (not an abort) among the
    // per-layer data, and the `TEXTURE_BOUND_EXEMPT` escape hatch means the
    // bound cannot be lifted into an unconditional invariant.
    let mut texture_raws = Vec::with_capacity(sec.bounded_count(n, 1)?);
    for layer in 0..layer_count {
        let raw = sec.u8()?;
        let texture = TextureIndex::decode(raw);
        let exempt = tex_flags
            .get(usize::from(layer))
            .is_some_and(|f| f.contains(TexFlags::TEXTURE_BOUND_EXEMPT));
        if u32::from(texture.index) >= texture_name_count && !exempt {
            return Err(MaterialError::TextureIndexOutOfRange {
                layer,
                index: texture.index,
                count: texture_name_count,
            });
        }
        texture_raws.push(raw);
    }

    let mut combines = Vec::with_capacity(n);
    if has_op_bytes {
        let _ = sec.bounded_count(n, 1)?;
        for texture_raw in &texture_raws {
            combines.push(CombineOp::decode(sec.u8()?, *texture_raw));
        }
    } else {
        combines.resize(n, CombineOp::DEFAULT);
    }

    // Every temporary above holds exactly `n` elements, so the zip is total
    // and there is no partial-record case to handle.
    let gathered = tex_flags
        .into_iter()
        .zip(tex_coords)
        .zip(tex_transforms.into_iter().zip(raw_ops))
        .zip(texture_raws.into_iter().zip(combines));
    let mut layers = Vec::with_capacity(n);
    for (((tex_flags, tex_coord), (tex_transform, raw_op)), (texture_raw, combine)) in gathered {
        layers.push(LayeredLayer {
            tex_flags,
            tex_coord,
            tex_transform,
            raw_op,
            texture: TextureIndex::decode(texture_raw),
            combine,
        });
    }
    Ok(layers)
}

/// ORs each material's layer flags together and sets
/// [`MaterialFlags::word1`]'s bit `1` where the client does.
fn fold_layer_flags(materials: &mut [LayeredMaterial], layers: &[LayeredLayer]) {
    for material in materials {
        let mut or: u32 = 0;
        for layer in layer_run(layers, material) {
            or |= layer.tex_flags.bits();
        }
        if or & TexFlags::MATERIAL_BIT1_TRIGGER != 0 {
            material.flags = material.flags.with_word1_bit1();
        }
    }
}

/// The slice of `layers` a material owns, empty if the range is not wholly
/// present. [`parse`] has already proved it is, via the sum check.
fn layer_run<'a>(layers: &'a [LayeredLayer], material: &LayeredMaterial) -> &'a [LayeredLayer] {
    let start = usize::try_from(material.layer_start).unwrap_or(usize::MAX);
    let end = start.saturating_add(usize::from(material.layer_count));
    layers.get(start..end).unwrap_or_default()
}

/// The cross-array invariant: a generated texcoord
/// without [`TexFlags::TRANSFORM`] must carry a zero texgen index. Where it
/// holds, the client sets model flag `0x8`.
///
/// This relates three different arrays, which is what makes it a real
/// integrity check rather than a range test — and Eden gets it for free.
fn check_texgen_invariant(
    layers: &[LayeredLayer],
    model_flags: &mut u32,
) -> Result<(), MaterialError> {
    for (i, layer) in layers.iter().enumerate() {
        if !layer.tex_coord.is_generated() || layer.tex_flags.contains(TexFlags::TRANSFORM) {
            continue;
        }
        if layer.tex_transform != 0 {
            return Err(MaterialError::TexGenOnGeneratedCoord {
                layer: u8::try_from(i).unwrap_or(u8::MAX),
                index: layer.tex_transform,
            });
        }
        *model_flags |= 0x8;
    }
    Ok(())
}
