//! Model materials: the two dialects authored in an FFNA *model* file's
//! geometry chunk.
//!
//! Model materials are **not in the map container**. They live in chunk
//! `0x0000_0FA0` of an FFNA *model* file — the same container framing
//! `crate::map` already walks, a different type byte, and a completely
//! different chunk id space. The map's 23-tag `crate::map::ChunkTag` table
//! does not apply here and must not be reused for it.
//!
//! Two dialects coexist in that one chunk and **both are parsed
//! unconditionally**, one after the other:
//!
//! | dialect | share of prop materials | carries |
//! |---|---|---|
//! | [`layered`] | ~10 % | flags, texcoord source, texgen index, texture index, two op arrays |
//! | [`binary`] | **~90 %** | flags, texture index, one op array, **and a texture-name table** |
//!
//! The binary dialect is the majority *and* the one with a variable-length
//! section, so it is the one that decides this parser's shape.
//!
//! # The fields the binary dialect does not have
//!
//! The binary dialect **omits the texcoord source and the texgen index**: its
//! per-layer data is `u16` flags + `u8` texture index + the optional `u8` op.
//!
//! So for ~90 % of prop materials those two values have **no on-disk
//! counterpart and are constructed at load**, and reproducing that
//! construction is part of Eden's pipeline. This module deliberately does not
//! do it: [`binary::BinaryLayer`] has no such fields, and nothing here
//! manufactures a default for them.
//!
//! # Which op array holds the texture ops
//!
//! The layered dialect's per-layer array 4 through [`types::ARRAY4_TABLE`]
//! ([`types::RawOpCode::get`]); the binary dialect's comes from the `.amat` `GRSN`
//! chunk ([`amat::AmatFile::tex_ops`]). The blend equation is
//! `BLEND_TABLE[final_stage_op]` over a 24-row table; see [`blend`](mod@blend) for the
//! pass mechanism and [`stages`] for the builder that uses it.
//!
//! # What this module does not decide
//!
//! **The sort band, past the table.** [`types::SortBand`] resolves what the
//! file states. It does not apply a default-sort fallback for the rest.
//!
//! **Depth state.** Not modelled, deliberately: materials never set it.
//!
//! # Renderer neutrality
//!
//! Everything this module produces is data: decoded integers, closed enums,
//! and byte ranges. [`flags::Cull`] is the only thing resembling pipeline
//! state and it is three named cases, not an API's values. Nothing here
//! knows there is a GPU, and `eden-assets` must never depend on vulkano —
//! `eden-render` maps these types and is the only crate that may.
//!
//! # The three parser questions
//!
//! 1. **Minimum valid input.** [`MIN_CHUNK_LEN`] = **84 bytes** (`0x54`),
//!    the geometry-chunk header alone, with the version word `0x26`, both
//!    material counts zero and the checked header fields in range. Anything
//!    shorter is rejected before a field is read, and both material parsers
//!    return success immediately on a zero material count.
//!
//! 2. **Maximum allocation.** **`3 * input.len()` plus 16 796 bytes. There is
//!    no input-independent ceiling.**
//!
//!    * Summing **final record widths** — `count * size_of::<T>()` — is not
//!      the peak: four gather sites hold **transients live simultaneously**,
//!      so the peak over the count caps is **2 378 853 bytes**, 1.50× the sum.
//!    * [`binary::BinaryMaterials::names`] is a `Vec<u8>` **whose total size
//!      no header field states** — it is bounded only by the remaining input.
//!      So **no input-independent ceiling exists at all**.
//!
//!    The anti-drift test compares `size_of::<T>()` against `T_DISK_LEN`: it
//!    guards a record growing a field and is blind to peak allocation.
//!
//!    The record-width sum, 1 589 636 bytes, is an arithmetic identity over
//!    the header's `u8`/`u16` count caps, useful for detecting a widened
//!    record, and **not** an allocation ceiling.
//!
//!    Every count is *also* validated with [`eden_core::Cursor::bounded_count`]
//!    against the bytes actually remaining, before the `Vec` is sized, so the
//!    input-relative ceiling is **`3 * input.len()` plus 16 796 bytes**. The
//!    factor is 3 and not 1 because **the decoded forms are wider than their
//!    on-disk ones**: a texture entry is 8 bytes on disk and 16 decoded, and
//!    the parse holds two transient `u32` arrays over the same region while
//!    it gathers them. Those per-record factors are pinned by
//!    `decoded_records_are_wider_than_their_on_disk_form`, so adding a field
//!    to a record cannot move this bound silently.
//!
//!    **One section is not bounded by any header count**: the binary
//!    dialect's texture-name table. It is bounded solely by the bytes that
//!    remain in the chunk, and it is therefore the one place this parser bounds
//!    against remaining input rather than against a declared count. It is why
//!    no single up-front span
//!    check can cover the binary section whole, unlike the layered one.
//!
//! 3. **Truncation, unknown version, invalid offset.**
//!    * *Truncation* is a hard [`MaterialError::Cursor`] and is never
//!      recovered from: a partial material set is not a state the model can be
//!      in.
//!    * *Unknown version* has two distinct cases and they are kept distinct.
//!      The chunk's own version word must be [`GEOMETRY_VERSION`], else
//!      [`MaterialError::UnsupportedGeometryVersion`]. And a layered material
//!      declaring pixel shader `8` is refused by name as
//!      [`MaterialError::ReservedPixelShader`].
//!
//!      Header `+0x20` **is not** a third case. It is a range-checked boolean:
//!      it must be `<= 7` and is only read as `!= 0`, so `1..=7` are one kind
//!      and all of them are accepted. `> 7` is
//!      [`MaterialError::InvalidOpSelector`] — *the file is wrong*. See
//!      [`types::OpSelector`] for the enumeration, and
//!      `tests/real_material_selector.rs` for the retail chunks it covers.
//!    * *Invalid offset*: there are none in the material area. Every
//!      position is cursor-relative, there is no offset table, and the only
//!      index fields are validated against counts the header already
//!      declared. No declared size is trusted: the layered section is read
//!      through a [`eden_core::Cursor::window`] sized by the header's own
//!      arithmetic, so a later field cannot walk out of it, and every count
//!      goes through `bounded_count` before it sizes anything.
//!
//! # Where the range checks are
//!
//! The header's three range checks (`+0x18 != 0xFF`, `+0x1C <= 0x7F`,
//! `+0x20 <= 7`) are applied by [`GeometryHeader::read`] while reading the
//! header.
//!
//! Readings that are easy to get wrong are recorded on the items concerned
//! ([`GeometryHeader::lights_count`], [`GeometryHeader::table_18_count`],
//! [`MaterialSection::parse`]'s note on `texture_name_count`, and
//! [`binary::TextureEntry`]).

pub mod amat;
pub mod amet;
pub mod binary;
pub mod blend;
pub mod dx9s;
pub mod flags;
pub mod layered;
pub mod light_anim;
pub mod lights;
pub mod stages;
pub mod types;

use eden_core::{Cursor, CursorError};

pub use amat::AmatFile;
pub use binary::BinaryMaterials;
pub use blend::{
    AlphaTest, BLEND_TABLE, BlendFactor, BlendRow, CompareFunc, GR_TEXOPS, alpha_test, blend,
};
pub use flags::{Cull, MaterialFlags, TexFlags};
pub use layered::LayeredMaterials;
pub use light_anim::{LightAnim, LightState};
pub use lights::{LIGHT_RECORD_LEN, LightKind, ModelLight};
pub use types::{
    CombineOp, OpSelector, PixelShaderId, RawOpCode, SortBand, TexCoordSource, TextureIndex,
};

/// The RIFF chunk id that holds a model's geometry, and therefore its
/// materials.
///
/// **Not a `crate::map::ChunkTag` `baseId`** — model and map chunk ids are
/// different spaces in the same container framing.
pub const GEOMETRY_CHUNK_ID: u32 = 0x0000_0FA0;

/// The only geometry-chunk version accepted, at `+0x00`.
pub const GEOMETRY_VERSION: u32 = 0x26;

/// The geometry-chunk header, and the smallest chunk this module accepts.
///
/// Fewer than this many bytes are rejected before any field is read.
pub const MIN_CHUNK_LEN: usize = 0x54;

// The light table's stride is `lights::LIGHT_RECORD_LEN`; it is not restated
// here, because one fact gets one home.

/// The header's `+0x18` value that is rejected outright.
const LAYERED_MATERIAL_COUNT_RESERVED: u8 = 0xFF;

/// The largest layered layer count accepted at `+0x1C`.
const LAYERED_LAYER_COUNT_MAX: u8 = 0x7F;

/// The fields of the `0x54`-byte geometry-chunk header that the material
/// subsystem reads.
///
/// Offsets not listed are read by other parts of the geometry parse (the
/// geoset array at `+0x44`, the bounds at `+0x38..+0x44`, and so on) and are
/// deliberately absent rather than carried as unknowns.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GeometryHeader {
    /// `+0x00`. Always [`GEOMETRY_VERSION`] — a chunk with any other value
    /// never reaches the parser.
    pub version: u32,
    /// `+0x08`. Section-present bits for the sections that *follow* the
    /// materials: `0x20` adds a `0x2E`-stride table, `0x80` a further
    /// section. Carried so a caller continuing the walk from
    /// [`MaterialSection::consumed_bytes`] knows what to expect.
    pub section_flags: u8,
    /// `+0x18`. `0xFF` is rejected, so the range is `0..=254`.
    pub layered_material_count: u8,
    /// `+0x19`.
    pub binary_material_count: u8,
    /// `+0x1A`. Entries in the binary dialect's texture table.
    pub binary_texture_count: u16,
    /// `+0x1C`. `> 0x7F` is rejected, so the range is `0..=127`.
    pub layered_layer_count: u8,
    /// `+0x1D`.
    pub binary_layer_count: u8,
    /// `+0x1E`. Entries in the binary dialect's UV-animation arrays.
    pub binary_uv_anim_count: u16,
    /// `+0x20`, validated. Governs the optional per-layer op byte array in
    /// **both** dialects.
    pub op_selector: OpSelector,
    /// `+0x24`. Model-level flags; bits `0x1000`, `0x10000` and `0x8000` matter.
    /// Carried raw; this module does not own them.
    pub model_flags: u32,
    /// `+0x30`: **the model's own light count** — records of
    /// [`lights::LIGHT_RECORD_LEN`] bytes sitting between the header and the
    /// materials, decoded by [`lights`].
    ///
    /// **Not the geoset count**: the geoset array is the `+0x44` count of
    /// `0x24`-stride records parsed *after* the materials. Every record is a
    /// real light.
    pub lights_count: u8,
    /// `+0x50`: the count of a **variable-length** table that also sits
    /// between the header and the materials. Each record is `0x18` bytes plus
    /// `r[0x08] * 7 + (r[0x0C] + r[0x10] + r[0x14]) * 8`.
    ///
    /// **Not a fixed-stride "geoset-descriptor count"**: the stride varies,
    /// and the section sits *before* the materials.
    ///
    /// The table is the model's light animation ([`light_anim`],
    /// [`MaterialSection::light_anims`]).
    pub table_18_count: u16,
}

impl GeometryHeader {
    /// Reads and validates the header, leaving `cur` positioned just past it.
    ///
    /// # Errors
    ///
    /// [`MaterialError::ShortChunk`],
    /// [`MaterialError::UnsupportedGeometryVersion`],
    /// [`MaterialError::ReservedLayeredMaterialCount`],
    /// [`MaterialError::LayeredLayerCountTooLarge`] or
    /// [`MaterialError::InvalidOpSelector`].
    pub fn read(cur: &mut Cursor<'_>) -> Result<Self, MaterialError> {
        if cur.remaining() < MIN_CHUNK_LEN {
            return Err(MaterialError::ShortChunk {
                available: u32::try_from(cur.remaining()).unwrap_or(u32::MAX),
            });
        }
        // Window first, then advance the caller's cursor: the reads below are
        // structurally unable to leave the header even though the check above
        // has already proved they fit.
        let mut head = cur.window(cur.position(), MIN_CHUNK_LEN)?;
        cur.skip(MIN_CHUNK_LEN)?;

        let version = head.u32_le()?;
        if version != GEOMETRY_VERSION {
            return Err(MaterialError::UnsupportedGeometryVersion { found: version });
        }
        head.skip(0x04)?; // +0x04, not read here
        let section_flags = head.u8()?; // +0x08
        head.skip(0x0F)?; // +0x09 ..= +0x17, not read here
        let layered_material_count = head.u8()?; // +0x18
        let binary_material_count = head.u8()?; // +0x19
        let binary_texture_count = head.u16_le()?; // +0x1A
        let layered_layer_count = head.u8()?; // +0x1C
        let binary_layer_count = head.u8()?; // +0x1D
        let binary_uv_anim_count = head.u16_le()?; // +0x1E
        let op_selector_raw = head.u32_le()?; // +0x20
        let model_flags = head.u32_le()?; // +0x24
        head.skip(0x08)?; // +0x28 ..= +0x2F, not read here
        let fixed_stride_table = head.u8()?; // +0x30
        head.skip(0x1F)?; // +0x31 ..= +0x4F, not read here
        let variable_stride_table = head.u16_le()?; // +0x50

        if layered_material_count == LAYERED_MATERIAL_COUNT_RESERVED {
            return Err(MaterialError::ReservedLayeredMaterialCount);
        }
        if layered_layer_count > LAYERED_LAYER_COUNT_MAX {
            return Err(MaterialError::LayeredLayerCountTooLarge {
                count: layered_layer_count,
            });
        }
        let op_selector = OpSelector::new(op_selector_raw)?;

        Ok(Self {
            version,
            section_flags,
            layered_material_count,
            binary_material_count,
            binary_texture_count,
            layered_layer_count,
            binary_layer_count,
            binary_uv_anim_count,
            op_selector,
            model_flags,
            lights_count: fixed_stride_table,
            table_18_count: variable_stride_table,
        })
    }
}

/// Everything the material area of a geometry chunk contains.
///
/// `PartialEq` but **not `Eq`**: [`MaterialSection::lights`] carries `f32`s.
#[derive(Clone, PartialEq, Debug)]
pub struct MaterialSection {
    /// The validated header.
    pub header: GeometryHeader,
    /// **The model's own lights**, from the `0x1C`-stride table the header's
    /// `+0x30` count precedes — decoded, not skipped. Empty when the header
    /// declares none, which is the common case for props.
    ///
    /// They are here because this is where the walk already was: the table
    /// sits *inside* the span this type parses, between the header and the
    /// materials. It is not material data and nothing in [`layered`] or
    /// [`binary`] reads it.
    pub lights: Vec<ModelLight>,
    /// The model's **light animation**, from the
    /// variable-length table the header's `+0x50` count precedes: per-frame
    /// colour, intensity and attenuation tracks over [`Self::lights`]
    /// ([`light_anim`]). Empty for almost every model.
    pub light_anims: Vec<LightAnim>,
    /// The layered dialect's materials and layers. Empty when the header
    /// declares no layered materials, in which case **no bytes were consumed
    /// for it** — see [`layered::parse`].
    pub layered: LayeredMaterials,
    /// The binary dialect's materials, layers, texture table and
    /// UV-animation entries.
    pub binary: BinaryMaterials,
    /// The model-level flag bits *this parse* contributes: `0x8` from the
    /// layered dialect's texgen invariant, `0x4` from a zero in the binary
    /// dialect's second UV-animation array.
    ///
    /// The geometry chunk has other bits for the same word, from
    /// [`GeometryHeader::model_flags`] and from sections outside the material
    /// area; those are not merged in here, because merging them would make
    /// this field claim knowledge of bytes this module never read.
    pub contributed_model_flags: u32,
    /// Bytes of the chunk consumed: the header, the two intervening tables,
    /// and both material sections.
    ///
    /// This is the offset at which the next section begins — the
    /// `0x2E`-stride table when [`GeometryHeader::section_flags`] has bit
    /// `0x20`, and so on down the chunk.
    pub consumed_bytes: usize,
}

impl MaterialSection {
    /// Parses the material area of a geometry chunk.
    ///
    /// `chunk` is the whole payload of chunk [`GEOMETRY_CHUNK_ID`], starting
    /// at its version word.
    ///
    /// `texture_name_count` is the entry count of the model's **`0x0FA5`
    /// string table**, which lives in a different chunk of the same file. The
    /// layered dialect's per-layer texture index is bounds-checked against
    /// it, so the real count is required. Pass `0` only when there is genuinely
    /// no such chunk; every layer without [`TexFlags::TEXTURE_BOUND_EXEMPT`]
    /// then fails.
    ///
    /// **The count now has one source and it is not a second read of the chunk's
    /// leading word:** [`crate::model::TextureTable::len`]. That table is
    /// also what the resulting [`TextureIndex`]
    /// resolves *against*, so taking the count from anywhere else is two
    /// copies of one fact with nothing keeping them equal.
    ///
    /// # Errors
    ///
    /// Any [`MaterialError`]. Nothing is recovered from and nothing partial
    /// is returned.
    pub fn parse(chunk: &[u8], texture_name_count: u32) -> Result<Self, MaterialError> {
        let mut cur = Cursor::new(chunk);
        let header = GeometryHeader::read(&mut cur)?;
        let (lights, light_anims) = read_pre_material_tables(&mut cur, &header)?;

        let mut contributed_model_flags = 0u32;
        let layered = layered::parse(
            &mut cur,
            &header,
            texture_name_count,
            &mut contributed_model_flags,
        )?;
        let binary = binary::parse(&mut cur, &header, &mut contributed_model_flags)?;

        Ok(Self {
            header,
            lights,
            light_anims,
            layered,
            binary,
            contributed_model_flags,
            consumed_bytes: cur.position(),
        })
    }
}

/// Decodes the two sections that sit between the header and the materials and
/// returns them: the lights, then their animation.
///
/// The material area does **not** begin at `+0x54`: both of these come first,
/// and a parser that starts the materials at `+0x54` reads the wrong bytes on
/// every model that has either.
///
/// The second drives the lights each frame ([`light_anim`]).
fn read_pre_material_tables(
    cur: &mut Cursor<'_>,
    header: &GeometryHeader,
) -> Result<(Vec<ModelLight>, Vec<LightAnim>), MaterialError> {
    let lights = lights::parse(cur, header.lights_count)?;
    let anims = light_anim::parse(cur, header.table_18_count)?;
    Ok((lights, anims))
}

/// Why parsing a material section failed.
///
/// Every variant carries **structural fields**, not formatted strings, so a
/// diagnostic can read the numbers without first knowing the variant.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MaterialError {
    /// A read ran past the end of the chunk.
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// The chunk is shorter than [`MIN_CHUNK_LEN`].
    #[error("geometry chunk is {available} bytes, needs at least {MIN_CHUNK_LEN}")]
    ShortChunk {
        /// Bytes actually present.
        available: u32,
    },

    /// The chunk's version word is not [`GEOMETRY_VERSION`].
    #[error("unsupported geometry chunk version {found:#x}, expected {GEOMETRY_VERSION:#x}")]
    UnsupportedGeometryVersion {
        /// The word actually present.
        found: u32,
    },

    /// Header `+0x20 > 7`, rejected outright.
    #[error("material op selector {selector} exceeds the maximum of 7")]
    InvalidOpSelector {
        /// The header field.
        selector: u32,
    },

    /// Header `+0x18 == 0xFF`, which is rejected.
    #[error("layered material count is the reserved value 0xFF")]
    ReservedLayeredMaterialCount,

    /// Header `+0x1C > 0x7F`, which is rejected.
    #[error("layered layer count {count} exceeds the maximum of 0x7F")]
    LayeredLayerCountTooLarge {
        /// The header field.
        count: u8,
    },

    /// A layered material declares pixel shader id `8`, which is refused.
    #[error("layered material {index} declares reserved pixel shader id 8")]
    ReservedPixelShader {
        /// Which material record.
        index: u8,
    },

    /// The per-material layer counts did not sum to the header's declared
    /// total — the layered dialect's own integrity check.
    #[error("layer counts sum to {summed}, header declares {declared}")]
    LayerCountMismatch {
        /// Sum over the material records.
        summed: u32,
        /// Header `+0x1C`.
        declared: u32,
    },

    /// The per-material texture-range lengths did not sum to the header's
    /// declared texture count — the binary dialect's equivalent.
    #[error("texture range lengths sum to {summed}, header declares {declared}")]
    TextureRangeMismatch {
        /// Sum over the material records.
        summed: u32,
        /// Header `+0x1A`.
        declared: u32,
    },

    /// A layered layer's texture index is outside the model's string table
    /// and the layer does not carry [`TexFlags::TEXTURE_BOUND_EXEMPT`].
    #[error("layer {layer} texture index {index} is outside a table of {count}")]
    TextureIndexOutOfRange {
        /// Which layer.
        layer: u8,
        /// The index, after masking off the flag bit.
        index: u8,
        /// The string table's entry count, as supplied to
        /// [`MaterialSection::parse`].
        count: u32,
    },

    /// A source `<= -4`: outside the three generated sources, refused.
    #[error("layer {layer} texcoord source {raw} is below the minimum of -3")]
    TexCoordOutOfDomain {
        /// Which layer.
        layer: u8,
        /// The raw signed byte.
        raw: i8,
    },

    /// A generated texcoord without [`TexFlags::TRANSFORM`] must carry a zero
    /// texgen index.
    #[error("layer {layer} has a generated texcoord but texgen index {index}")]
    TexGenOnGeneratedCoord {
        /// Which layer.
        layer: u8,
        /// The non-zero texgen index.
        index: u32,
    },

    /// A texture name ran to the end of the chunk without a NUL.
    #[error("texture name is not NUL-terminated before the end of the chunk")]
    UnterminatedName,

    /// The concatenated texture names exceeded what a `u32` offset can
    /// address. Unreachable for any chunk within `MAX_ASSET_BYTES`; present
    /// so the conversion is total rather than assumed.
    #[error("texture name table exceeds 4 GiB")]
    NameTableTooLarge,

    /// A section's declared span overflowed while being computed. Unreachable
    /// for the layered section, whose counts are bytes; present so no
    /// multiply in this module is unchecked.
    #[error("a section's declared span overflowed")]
    SectionSizeOverflow,
}

#[cfg(test)]
mod tests;
