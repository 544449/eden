//! The **binary** (`uts1` / AMAT) material dialect.
//!
//! About 90 % of prop materials, and the dialect that decides this parser's
//! shape, because it is the only one with a variable-length section: a table
//! of NUL-terminated texture names whose total size no header field states.
//!
//! # What this dialect cannot say
//!
//! It carries flags, a texture index and a combine op per layer, and **no
//! texcoord source and no texgen index**. The bytes are not there: the
//! per-layer stride is `3 + (selector != 0)`, which is exactly `u16` flags plus
//! `u8` texture index plus the optional `u8` op, with nothing left over.
//!
//! So for ~90 % of prop materials the runtime's `texArray` and `texTransform`
//! have **no on-disk counterpart and are constructed at load**. Eden must
//! reproduce that construction, and this parser deliberately does not invent
//! it: [`BinaryLayer`] has no such fields, and the derivation belongs to
//! whatever builds a draw from these records. Unrecognised negative texcoord
//! sources are clamped to `-2`.
//!
//! # Section order
//!
//! In order: material records (`count * 9`), the
//! layer arrays (`count * (3 | 4)`), the texture arrays (`count * 8`), then
//! `texture_count` NUL-terminated strings, then the UV-animation arrays
//! (`count * 8`). Everything before the strings is bounds-checked up front; the strings
//! are bounded only by the bytes that remain, which is the one place a hostile
//! file can push allocation.

use eden_core::Cursor;

use super::flags::MaterialFlags;
use super::types::{CombineOp, TextureIndex};
use super::{GeometryHeader, MaterialError};

/// On-disk size of a binary material record.
pub const MATERIAL_RECORD_LEN: usize = 9;

/// On-disk bytes per layer before the optional op byte: `u16 + u8`.
pub const LAYER_BYTES_BASE: usize = 3;

/// The extra byte per layer contributed by the op array.
pub const LAYER_BYTES_OP: usize = 1;

/// On-disk bytes per texture entry: two parallel `u32` arrays, not an
/// interleaved record.
pub const TEXTURE_ENTRY_LEN: usize = 8;

/// On-disk bytes per UV-animation entry: two parallel `u32` arrays.
pub const UV_ANIM_ENTRY_LEN: usize = 8;

/// One binary material: a 9-byte record owning a contiguous slice of the
/// texture table.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BinaryMaterial {
    /// Record byte 0, decoded as in the layered dialect.
    /// [`MaterialFlags::word1`]'s bit `1` is set unconditionally here, which is
    /// one of the two structural asymmetries between the dialects.
    pub flags: MaterialFlags,
    /// Record byte 1: **the index of this material's `.amat` file in the
    /// model's `0x0FAD` table**.
    ///
    /// Not a sort order.
    /// Entry `byte 1` of the model's `0x0FAD` table is the file to load. That
    /// chunk has `0x0FA5`'s format, so `TextureTable::file_id(amat_index)` is
    /// the `.amat` file id.
    pub amat_index: u8,
    /// Record bytes 2..6 as a little-endian `u32`. **No consumer is known.**
    pub unknown_word: u32,
    /// Record byte 6: **how many layers this material owns**, from
    /// [`BinaryMaterial::layer_start`].
    ///
    /// The layers are read from a running cursor advanced by this field. The
    /// sum is not checked by [`parse`]; [`BinaryMaterials::layers_of`] clips.
    pub layer_count: u8,
    /// Record byte 8: how many UV-animation entries this material owns. The same
    /// cursor walk as `layer_count`.
    pub uv_anim_count: u8,
    /// Index of this material's first layer in [`BinaryMaterials::layers`]:
    /// the running sum of the `layer_count`s before it.
    pub layer_start: u32,
    /// Start of this material's slice of [`BinaryMaterials::textures`].
    pub texture_start: u32,
    /// Record byte 7: the slice's length.
    ///
    /// These must sum to the header's texture count, so the slices tile the
    /// table exactly. That sum is this dialect's texture indexing model.
    pub texture_count: u8,
}

/// One binary layer. Three fields, and the two the layered dialect has and
/// this one does not are absent from the format.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BinaryLayer {
    /// `u16` → the **same** texture-flag decoder the layered dialect uses.
    pub tex_flags: super::flags::TexFlags,
    /// `u8`. Not bounds-checked: the layered dialect's index is checked against
    /// the string table and this one is not.
    pub texture: TextureIndex,
    /// `u8`, or [`CombineOp::DEFAULT`] when the op array is absent. Same
    /// table, same `0x20` bit, same op-5 downgrade as the layered dialect.
    pub combine: CombineOp,
}

/// One texture-table entry: two unread words and a name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TextureEntry {
    /// First parallel array. **Meaning NOT DETERMINED.**
    pub unknown_0: u32,
    /// Second parallel array. **Meaning NOT DETERMINED.**
    pub unknown_1: u32,
    /// Byte offset of this entry's name in [`BinaryMaterials::names`].
    pub name_start: u32,
    /// Length of the name in bytes, NUL excluded.
    pub name_len: u32,
}

/// One UV-animation entry: two parallel `u32` arrays.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct UvAnimEntry {
    /// First parallel array. **Meaning NOT DETERMINED.**
    pub unknown_0: u32,
    /// Second parallel array. **Meaning NOT DETERMINED.**
    ///
    /// A **zero** here sets model flag `0x4` — a flag set by the absence of a
    /// value rather than its presence, which is worth noticing before anyone
    /// reads this as a scale or a rate.
    pub unknown_1: u32,
}

/// The binary dialect's whole contribution to a geometry chunk.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct BinaryMaterials {
    /// Materials in file order.
    pub materials: Vec<BinaryMaterial>,
    /// All layers, concatenated in file order. A material's own run is
    /// [`BinaryMaterials::layers_of`], partitioned by record byte 6.
    pub layers: Vec<BinaryLayer>,
    /// The texture table. Each material owns a contiguous slice of it.
    pub textures: Vec<TextureEntry>,
    /// Every texture name, concatenated without their NUL terminators.
    ///
    /// One allocation for the whole table rather than one per name: the name
    /// count is a `u16`, so per-name allocation would put 65 535 heap blocks
    /// behind a `u16` an attacker controls. Held as bytes, not `String`,
    /// because nothing establishes the encoding — [`BinaryMaterials::name`]
    /// hands back the bytes and [`BinaryMaterials::name_str`] offers the
    /// UTF-8 reading for callers willing to assume it.
    pub names: Vec<u8>,
    /// UV-animation entries in file order.
    pub uv_anims: Vec<UvAnimEntry>,
}

impl BinaryMaterials {
    /// The layers `material` owns: `layer_count` from `layer_start`.
    ///
    /// Clipped to the array, and empty if the run starts past it: a run that
    /// overhangs is malformed input rather than something to reproduce.
    #[must_use]
    pub fn layers_of(&self, material: &BinaryMaterial) -> &[BinaryLayer] {
        let start = usize::try_from(material.layer_start)
            .unwrap_or(usize::MAX)
            .min(self.layers.len());
        let end = start
            .saturating_add(usize::from(material.layer_count))
            .min(self.layers.len());
        self.layers.get(start..end).unwrap_or_default()
    }

    /// The texture entries `material` owns.
    #[must_use]
    pub fn textures_of(&self, material: &BinaryMaterial) -> &[TextureEntry] {
        let start = usize::try_from(material.texture_start).unwrap_or(usize::MAX);
        let end = start.saturating_add(usize::from(material.texture_count));
        self.textures.get(start..end).unwrap_or_default()
    }

    /// One texture entry's name, as raw bytes.
    #[must_use]
    pub fn name(&self, entry: &TextureEntry) -> &[u8] {
        let start = usize::try_from(entry.name_start).unwrap_or(usize::MAX);
        let end = start.saturating_add(usize::try_from(entry.name_len).unwrap_or(0));
        self.names.get(start..end).unwrap_or_default()
    }

    /// One texture entry's name as `&str`, or `None` if it is not UTF-8.
    #[must_use]
    pub fn name_str(&self, entry: &TextureEntry) -> Option<&str> {
        core::str::from_utf8(self.name(entry)).ok()
    }
}

/// On-disk bytes of everything in the binary section *except* the name table,
/// or `None` on overflow.
///
/// The name table is deliberately excluded: it is the one section whose size
/// no header field states, so a "total size" that included it would be a
/// number this function cannot know. See the module docs' three parser
/// questions.
#[must_use]
pub fn fixed_section_len(header: &GeometryHeader) -> Option<usize> {
    let per_layer = if header.op_selector.has_op_bytes() {
        LAYER_BYTES_BASE.checked_add(LAYER_BYTES_OP)?
    } else {
        LAYER_BYTES_BASE
    };
    let materials = usize::from(header.binary_material_count).checked_mul(MATERIAL_RECORD_LEN)?;
    let layers = usize::from(header.binary_layer_count).checked_mul(per_layer)?;
    let textures = usize::from(header.binary_texture_count).checked_mul(TEXTURE_ENTRY_LEN)?;
    let uv_anims = usize::from(header.binary_uv_anim_count).checked_mul(UV_ANIM_ENTRY_LEN)?;
    materials
        .checked_add(layers)?
        .checked_add(textures)?
        .checked_add(uv_anims)
}

/// Parses the binary section, advancing `cur` past it.
///
/// `model_flags` accumulates the bits this parse contributes; the binary
/// parser sets bit `0x4`.
///
/// **A zero material count consumes nothing** — the same early return as the
/// layered dialect, and the same consequence.
///
/// # Errors
///
/// [`MaterialError::TextureRangeMismatch`] if the per-material texture counts
/// do not tile the declared table, [`MaterialError::UnterminatedName`] if a
/// name runs to the end of the input without a NUL, or
/// [`MaterialError::Cursor`] for any truncation.
pub fn parse(
    cur: &mut Cursor<'_>,
    header: &GeometryHeader,
    model_flags: &mut u32,
) -> Result<BinaryMaterials, MaterialError> {
    if header.binary_material_count == 0 {
        return Ok(BinaryMaterials::default());
    }

    let materials = read_materials(cur, header)?;
    let layers = read_layers(cur, header)?;
    let (textures, names) = read_texture_table(cur, header)?;
    let uv_anims = read_uv_anims(cur, header, model_flags)?;

    Ok(BinaryMaterials {
        materials,
        layers,
        textures,
        names,
        uv_anims,
    })
}

/// Reads the 9-byte material records and checks the rule that the
/// per-material texture counts must sum to the header's declared count.
fn read_materials(
    cur: &mut Cursor<'_>,
    header: &GeometryHeader,
) -> Result<Vec<BinaryMaterial>, MaterialError> {
    let n = usize::from(header.binary_material_count);
    let count = cur.bounded_count(n, MATERIAL_RECORD_LEN)?;
    let mut materials = Vec::with_capacity(count);
    let mut summed: u32 = 0;
    let mut layer_start: u32 = 0;

    for _ in 0..n {
        let b0 = cur.u8()?;
        let amat_index = cur.u8()?;
        let unknown_word = cur.u32_le()?;
        let layer_count = cur.u8()?;
        let texture_count = cur.u8()?;
        let uv_anim_count = cur.u8()?;

        materials.push(BinaryMaterial {
            // Bit 1 of the second word is set unconditionally in this dialect,
            // with no layer-flag test.
            flags: MaterialFlags::decode(b0).with_word1_bit1(),
            amat_index,
            unknown_word,
            layer_count,
            uv_anim_count,
            layer_start,
            texture_start: summed,
            texture_count,
        });
        // Bounded by 255 * 255 like `summed`; cannot wrap.
        layer_start = layer_start.saturating_add(u32::from(layer_count));
        // At most 255 materials each contributing at most 255, so the total
        // is bounded by 65 025 and cannot wrap.
        summed = summed.saturating_add(u32::from(texture_count));
    }

    if summed != u32::from(header.binary_texture_count) {
        return Err(MaterialError::TextureRangeMismatch {
            summed,
            declared: u32::from(header.binary_texture_count),
        });
    }
    Ok(materials)
}

/// Reads the two or three parallel per-layer arrays.
fn read_layers(
    cur: &mut Cursor<'_>,
    header: &GeometryHeader,
) -> Result<Vec<BinaryLayer>, MaterialError> {
    let n = usize::from(header.binary_layer_count);

    let mut tex_flags = Vec::with_capacity(cur.bounded_count(n, 2)?);
    for _ in 0..n {
        tex_flags.push(super::flags::TexFlags::decode(cur.u16_le()?));
    }

    let mut texture_raws = Vec::with_capacity(cur.bounded_count(n, 1)?);
    for _ in 0..n {
        texture_raws.push(cur.u8()?);
    }

    let mut combines = Vec::with_capacity(n);
    if header.op_selector.has_op_bytes() {
        let _ = cur.bounded_count(n, 1)?;
        for texture_raw in &texture_raws {
            combines.push(CombineOp::decode(cur.u8()?, *texture_raw));
        }
    } else {
        combines.resize(n, CombineOp::DEFAULT);
    }

    let mut layers = Vec::with_capacity(n);
    for ((tex_flags, texture_raw), combine) in tex_flags.into_iter().zip(texture_raws).zip(combines)
    {
        layers.push(BinaryLayer {
            tex_flags,
            texture: TextureIndex::decode(texture_raw),
            combine,
        });
    }
    Ok(layers)
}

/// Reads the two parallel `u32` texture arrays and then the name table.
///
/// The two arrays are *not* an interleaved 8-byte record: `count` words of one
/// field come first and then `count` of the other. Reading it as a record would
/// transpose every pair.
fn read_texture_table(
    cur: &mut Cursor<'_>,
    header: &GeometryHeader,
) -> Result<(Vec<TextureEntry>, Vec<u8>), MaterialError> {
    let n = usize::from(header.binary_texture_count);
    let count = cur.bounded_count(n, TEXTURE_ENTRY_LEN)?;

    let mut first = Vec::with_capacity(count);
    for _ in 0..n {
        first.push(cur.u32_le()?);
    }
    let mut second = Vec::with_capacity(count);
    for _ in 0..n {
        second.push(cur.u32_le()?);
    }

    // The name table is the only section not bounded by a header count. It
    // is bounded here by the bytes that remain and nothing else, which is why
    // no up-front span check covers this parser whole.
    let mut names: Vec<u8> = Vec::new();
    let mut entries = Vec::with_capacity(count);
    for (unknown_0, unknown_1) in first.into_iter().zip(second) {
        let name_start =
            u32::try_from(names.len()).map_err(|_| MaterialError::NameTableTooLarge)?;
        let bytes = read_nul_terminated(cur)?;
        names.extend_from_slice(bytes);
        let name_len = u32::try_from(bytes.len()).map_err(|_| MaterialError::NameTableTooLarge)?;
        entries.push(TextureEntry {
            unknown_0,
            unknown_1,
            name_start,
            name_len,
        });
    }
    Ok((entries, names))
}

/// Reads one NUL-terminated string, returning it without the terminator and
/// leaving the cursor past it.
///
/// It scans forward for a NUL and **fails** rather than accepting an
/// unterminated run at the end of the buffer. Nothing is allocated by the scan
/// itself.
fn read_nul_terminated<'a>(cur: &mut Cursor<'a>) -> Result<&'a [u8], MaterialError> {
    let start = cur.position();
    loop {
        if cur.u8()? == 0 {
            break;
        }
    }
    // `cur.position()` is now one past the NUL, and both it and `start` are
    // positions the cursor itself produced, so the subtraction is exact.
    let len = cur
        .position()
        .checked_sub(start)
        .and_then(|n| n.checked_sub(1))
        .ok_or(MaterialError::UnterminatedName)?;
    let mut window = cur.window(start, len)?;
    window.take(len).map_err(MaterialError::Cursor)
}

/// Reads the two parallel `u32` UV-animation arrays.
fn read_uv_anims(
    cur: &mut Cursor<'_>,
    header: &GeometryHeader,
    model_flags: &mut u32,
) -> Result<Vec<UvAnimEntry>, MaterialError> {
    let n = usize::from(header.binary_uv_anim_count);
    let count = cur.bounded_count(n, UV_ANIM_ENTRY_LEN)?;

    let mut first = Vec::with_capacity(count);
    for _ in 0..n {
        first.push(cur.u32_le()?);
    }
    let mut entries = Vec::with_capacity(count);
    for unknown_0 in first {
        let unknown_1 = cur.u32_le()?;
        if unknown_1 == 0 {
            *model_flags |= 0x4;
        }
        entries.push(UvAnimEntry {
            unknown_0,
            unknown_1,
        });
    }
    Ok(entries)
}
