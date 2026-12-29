//! The model-effect table, `.amet`: what an agent's hover, damage flash and
//! glow add to its materials.
//!
//! The game uses one, the archive file [`AMET_FILE_ID`]. The magic and version
//! are checked; every array is a self-relative offset. Each layered record's
//! ops go through the 13-entry table (the layered materials'
//! [`ARRAY4_TABLE`]), its flags through the texture-flag decoder
//! ([`TexFlags::decode_wide`]) and its negative texcoords through the convert
//! table ([`GENERATED_COORDS`]). A key's layers are APPENDED to the material's
//! own. Field names from GWCA `EffectTable.h`.
//!
//! Source: the layout from GWCA.

use super::flags::TexFlags;
use super::types::{ARRAY4_TABLE, GENERATED_COORDS};

/// The archive file `0x325AF`: the only model-effect table.
pub const AMET_FILE_ID: u32 = 0x325AF;

/// `'AMET'`, little-endian.
pub const AMET_MAGIC: u32 = 0x5445_4D41;
/// The only accepted version.
pub const AMET_VERSION: u32 = 1;
/// `AmetData::flags` bit 0: the name tables hold `.dat` file ids.
pub const AMET_NAMES_ARE_FILE_IDS: u32 = 0x1;
/// The most bytes the parse may read through the tables per byte of the
/// file; the retail table reads under 0.01 per byte, and a file whose entries
/// alias one record would otherwise decode to the square of its size.
pub const DECODE_BYTES_PER_FILE_BYTE: usize = 4;
/// The layer cap, base plus appended.
pub const MAX_MATERIAL_LAYERS: usize = 16;

/// The agent's hover: the cursor is over the agent.
pub const EFFECT_HOVER: u8 = 5;
/// The character's highlight: the damage / spell flash.
pub const EFFECT_DAMAGE: u8 = 8;

// `AmetData` fields (GWCA `EffectTable.h`).
const MAGIC: usize = 0x00;
const VERSION: usize = 0x04;
const FLAGS: usize = 0x0C;
const KEY_COUNT: usize = 0x10;
const KEYS: usize = 0x14;
const LAYERED_EFFECTS: usize = 0x1C;
const TEX_COUNT: usize = 0x34;
const TEX_NAMES: usize = 0x38;
const COLOR_COUNT: usize = 0x3C;
const COLORS: usize = 0x40;

// `AmetLayeredEffect` fields.
const EFFECT_FLAGS: usize = 0x00;
const EFFECT_LAYER_COUNT: usize = 0x04;
const EFFECT_TEX_OP: usize = 0x08;
const EFFECT_TEX_TYPE: usize = 0x0C;
const EFFECT_TEX_INDEX: usize = 0x10;
const EFFECT_TEX_FLAGS: usize = 0x14;
const EFFECT_TEX_COORD: usize = 0x18;

/// `AmetTexType`: any other value is refused.
const TEX_SOLID_COLOR: u32 = 0;
const TEX_NAMED: u32 = 1;
const TEX_NONE: u32 = 2;

/// What an appended layer samples (`AmetTexType`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EffectTexture {
    /// `AMET_TEX_SOLID_COLOR`: [`Amet::colour`] of this index, built into a
    /// 4x4 solid texture at load.
    Solid(u32),
    /// `AMET_TEX_NAMED`: [`Amet::named`] of this index.
    Named(u32),
    /// `AMET_TEX_NONE`: no texture.
    None,
}

/// One appended layer, converted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EffectLayer {
    /// The runtime texture-stage op (disk through [`ARRAY4_TABLE`], `>= 13` → 0).
    pub op: u32,
    /// What it samples.
    pub texture: EffectTexture,
    /// The runtime texFlags word.
    pub tex_flags: TexFlags,
    /// A mesh UV set `>= 0`, or a generated texcoord `-1..=-3`.
    pub tex_coord: i8,
}

/// One effect key's layered recipe (`AmetLayeredEffect`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LayeredEffect {
    /// Bit 0: the key wants the effect-colour update; bit 1: an animated
    /// texture transform on the appended layers.
    pub flags: u32,
    /// The layers it appends.
    pub layers: Vec<EffectLayer>,
}

/// The parsed table: keys, their layered recipes, the solid colours, the
/// named textures, and the binary side ([`Amet::binary`], decoded on ask).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Amet {
    keys: Vec<u32>,
    layered: Vec<LayeredEffect>,
    colours: Vec<u32>,
    named: Vec<u32>,
    /// `AmetData::binary_material_names`: the `.amat` file ids, sorted.
    binary_names: Vec<u32>,
    /// Per key, the file offset of its `AmetBinaryEffect[binary_names]`.
    binary_effects: Vec<usize>,
    /// The file, for the binary records' self-relative arrays.
    bytes: Vec<u8>,
}

/// One key's replacement for one binary material (`AmetBinaryEffect`): the
/// `.amat` file the material is rebuilt from, its layer list, and the constants
/// it sets.
#[derive(Clone, PartialEq, Debug)]
pub struct BinaryEffect {
    /// The replacement `.amat` file id (record `+0x00`, a file id when the
    /// names are).
    pub amat: u32,
    /// The layer list, replacing the material's.
    pub layers: Vec<BinaryEffectLayer>,
    /// The shader constants (`constant_kind == 3`), by name.
    pub constants: Vec<(String, [f32; 4])>,
}

/// One replacement layer's texture (`AmetTexType` on the binary path).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BinaryEffectLayer {
    /// `1`: the effect table's named texture of this index.
    Named(u32),
    /// `2`: the material's own layer of this index (its blit slot's
    /// texture where one is bound).
    Own(u32),
}

// `AmetData`'s binary fields.
const BINARY_MATERIAL_COUNT: usize = 0x20;
const BINARY_MATERIAL_NAMES: usize = 0x24;
const BINARY_EFFECTS: usize = 0x28;
const CONSTANT_NAMES: usize = 0x30;
const CONSTANT_VALUES: usize = 0x48;
/// `AmetBinaryEffect`'s stride and fields.
const BINARY_EFFECT_LEN: usize = 0x20;
const BINARY_LAYER_COUNT: usize = 0x04;
const BINARY_TEX_TYPE: usize = 0x08;
const BINARY_TEX_INDEX: usize = 0x0C;
const BINARY_CONSTANT_COUNT: usize = 0x10;
const BINARY_CONSTANT_NAME: usize = 0x14;
const BINARY_CONSTANT_KIND: usize = 0x18;
const BINARY_CONSTANT_VALUE: usize = 0x1C;
/// `constant_kind` 3: a shader constant.
const CONSTANT_KIND_SHADER: u32 = 3;
/// A constant value's bytes: four floats.
const CONSTANT_VALUE_LEN: usize = 0x10;

/// Why an `.amet` file did not parse.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AmetError {
    /// Not `'AMET'` version 1.
    #[error("not an AMET v1 file")]
    NotAmet,
    /// A field or array lies outside the file.
    #[error("an AMET array lies outside the file")]
    OutOfBounds,
    /// The name tables hold strings, not file ids (retail sets the bit).
    #[error("the AMET names are strings, not file ids")]
    NamedByString,
    /// An `AmetTexType` that is refused.
    #[error("the client refuses texture kind {0}")]
    TexType(u32),
    /// A texcoord `<= -4`, past the convert table.
    #[error("texcoord {0} is below the range the client converts")]
    TexCoord(i32),
    /// The tables decode to more than [`DECODE_BYTES_PER_FILE_BYTE`] times
    /// the file: entries aliasing one record many times over.
    #[error("the AMET tables decode to more than {DECODE_BYTES_PER_FILE_BYTE}x the file")]
    DecodeBudget,
}

impl Amet {
    /// Parses the table.
    ///
    /// # Errors
    ///
    /// Any [`AmetError`].
    pub fn parse(bytes: &[u8]) -> Result<Self, AmetError> {
        if word(bytes, MAGIC)? != AMET_MAGIC || word(bytes, VERSION)? != AMET_VERSION {
            return Err(AmetError::NotAmet);
        }
        if word(bytes, FLAGS)? & AMET_NAMES_ARE_FILE_IDS == 0 {
            return Err(AmetError::NamedByString);
        }
        let b = &mut Budget::for_file(bytes);
        let key_count = count(bytes, KEY_COUNT)?;
        let keys = array(bytes, b, KEYS, key_count)?;
        let layered = array_at(bytes, b, LAYERED_EFFECTS, key_count)?
            .into_iter()
            .map(|(at, rel)| layered_effect(bytes, b, target(at, rel)?))
            .collect::<Result<_, _>>()?;
        let colours = array(bytes, b, COLORS, count(bytes, COLOR_COUNT)?)?;
        let named = array(bytes, b, TEX_NAMES, count(bytes, TEX_COUNT)?)?;
        let binary_names = array(
            bytes,
            b,
            BINARY_MATERIAL_NAMES,
            count(bytes, BINARY_MATERIAL_COUNT)?,
        )?;
        let binary_effects = array_at(bytes, b, BINARY_EFFECTS, key_count)?
            .into_iter()
            .map(|(at, rel)| target(at, rel))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            keys,
            layered,
            colours,
            named,
            binary_names,
            binary_effects,
            bytes: bytes.to_vec(),
        })
    }

    /// Key `key`'s replacement for the binary material loaded from `.amat`
    /// file `amat`; `None` when there is no effect or no entry, and the global
    /// fallback material is used.
    ///
    /// # Errors
    ///
    /// [`AmetError::OutOfBounds`] or [`AmetError::TexType`] when the record
    /// will not decode.
    pub fn binary(&self, key: u32, amat: u32) -> Result<Option<BinaryEffect>, AmetError> {
        let (Ok(key_at), Ok(name_at)) = (
            self.keys.binary_search(&key),
            self.binary_names.binary_search(&amat),
        ) else {
            return Ok(None);
        };
        let at = self
            .binary_effects
            .get(key_at)
            .and_then(|&base| name_at.checked_mul(BINARY_EFFECT_LEN)?.checked_add(base))
            .ok_or(AmetError::OutOfBounds)?;
        let bytes = self.bytes.as_slice();
        let b = &mut Budget::for_file(bytes);
        let replacement = word(bytes, at)?;
        if replacement == 0 {
            return Ok(None);
        }
        let field = |f: usize| at.checked_add(f).ok_or(AmetError::OutOfBounds);
        let n = count(bytes, field(BINARY_LAYER_COUNT)?)?;
        let kinds = array(bytes, b, field(BINARY_TEX_TYPE)?, n)?;
        let indices = array(bytes, b, field(BINARY_TEX_INDEX)?, n)?;
        let layers = kinds
            .iter()
            .zip(&indices)
            .map(|(&kind, &index)| match kind {
                TEX_NAMED => Ok(BinaryEffectLayer::Named(index)),
                TEX_NONE => Ok(BinaryEffectLayer::Own(index)),
                other => Err(AmetError::TexType(other)),
            })
            .collect::<Result<_, _>>()?;
        let c = count(bytes, field(BINARY_CONSTANT_COUNT)?)?;
        let names = array(bytes, b, field(BINARY_CONSTANT_NAME)?, c)?;
        let kinds = array(bytes, b, field(BINARY_CONSTANT_KIND)?, c)?;
        let values = array(bytes, b, field(BINARY_CONSTANT_VALUE)?, c)?;
        let mut constants = Vec::new();
        for ((&name, &kind), &value) in names.iter().zip(&kinds).zip(&values) {
            if kind == CONSTANT_KIND_SHADER {
                constants.push((self.constant_name(name)?, self.constant_value(value)?));
            }
        }
        Ok(Some(BinaryEffect {
            amat: replacement,
            layers,
            constants,
        }))
    }

    /// `AmetData::constant_names[index]`: a self-relative C string reached
    /// through a self-relative table.
    fn constant_name(&self, index: u32) -> Result<String, AmetError> {
        let bytes = self.bytes.as_slice();
        let table = target(CONSTANT_NAMES, word(bytes, CONSTANT_NAMES)?)?;
        let slot = usize::try_from(index)
            .ok()
            .and_then(|i| i.checked_mul(4))
            .and_then(|o| table.checked_add(o))
            .ok_or(AmetError::OutOfBounds)?;
        let start = target(slot, word(bytes, slot)?)?;
        let rest = bytes.get(start..).ok_or(AmetError::OutOfBounds)?;
        let len = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or(AmetError::OutOfBounds)?;
        let name = rest.get(..len).ok_or(AmetError::OutOfBounds)?;
        Ok(String::from_utf8_lossy(name).into_owned())
    }

    /// `AmetData::constant_values[index]`, four floats.
    fn constant_value(&self, index: u32) -> Result<[f32; 4], AmetError> {
        let bytes = self.bytes.as_slice();
        let table = target(CONSTANT_VALUES, word(bytes, CONSTANT_VALUES)?)?;
        let at = usize::try_from(index)
            .ok()
            .and_then(|i| i.checked_mul(CONSTANT_VALUE_LEN))
            .and_then(|o| table.checked_add(o))
            .ok_or(AmetError::OutOfBounds)?;
        let mut out = [0.0; 4];
        for (k, slot) in out.iter_mut().enumerate() {
            let o = k
                .checked_mul(4)
                .and_then(|o| at.checked_add(o))
                .ok_or(AmetError::OutOfBounds)?;
            *slot = f32::from_bits(word(bytes, o)?);
        }
        Ok(out)
    }

    /// The recipe for `key`, the instance's packed effect set (one id per
    /// byte, ascending: hover alone is `5`, hover with the damage flash
    /// `0x508`); `None` when there is no effect.
    #[must_use]
    pub fn layered(&self, key: u32) -> Option<&LayeredEffect> {
        let at = self.keys.binary_search(&key).ok()?;
        self.layered.get(at)
    }

    /// Solid colour `index` as `0xAARRGGBB` (`Color4b` is B, G, R, A).
    #[must_use]
    pub fn colour(&self, index: u32) -> Option<u32> {
        self.colours.get(usize::try_from(index).ok()?).copied()
    }

    /// Named texture `index`'s `.dat` file id.
    #[must_use]
    pub fn named(&self, index: u32) -> Option<u32> {
        self.named.get(usize::try_from(index).ok()?).copied()
    }
}

/// The packed key for a set of effect ids: ascending, one per byte
/// (four bytes).
#[must_use]
pub fn effect_key(ids: &[u8]) -> u32 {
    let mut sorted: Vec<u8> = ids.iter().copied().filter(|&id| id != 0).collect();
    sorted.sort_unstable();
    sorted.dedup();
    sorted
        .iter()
        .take(4)
        .fold(0, |key, &id| (key << 8) | u32::from(id))
}

fn layered_effect(bytes: &[u8], b: &mut Budget, at: usize) -> Result<LayeredEffect, AmetError> {
    let field = |f: usize| at.checked_add(f).ok_or(AmetError::OutOfBounds);
    let flags = word(bytes, field(EFFECT_FLAGS)?)?;
    let n = count(bytes, field(EFFECT_LAYER_COUNT)?)?;
    let ops = array(bytes, b, field(EFFECT_TEX_OP)?, n)?;
    let kinds = array(bytes, b, field(EFFECT_TEX_TYPE)?, n)?;
    let indices = array(bytes, b, field(EFFECT_TEX_INDEX)?, n)?;
    let tex_flags = array(bytes, b, field(EFFECT_TEX_FLAGS)?, n)?;
    let coords = array(bytes, b, field(EFFECT_TEX_COORD)?, n)?;
    let layers = (0..n)
        .map(|i| {
            let get = |v: &[u32]| v.get(i).copied().unwrap_or(0);
            let index = get(&indices);
            let texture = match get(&kinds) {
                TEX_SOLID_COLOR => EffectTexture::Solid(index),
                TEX_NAMED => EffectTexture::Named(index),
                TEX_NONE => EffectTexture::None,
                other => return Err(AmetError::TexType(other)),
            };
            #[expect(
                clippy::cast_possible_wrap,
                reason = "the client reads this field as a signed int"
            )]
            let coord = get(&coords) as i32;
            Ok(EffectLayer {
                op: usize::try_from(get(&ops))
                    .ok()
                    .and_then(|op| ARRAY4_TABLE.get(op))
                    .copied()
                    .unwrap_or(0),
                texture,
                tex_flags: TexFlags::decode_wide(get(&tex_flags)),
                tex_coord: tex_coord(coord)?,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(LayeredEffect { flags, layers })
}

/// A converted texcoord: `>= 0` kept, `~value` indexes [`GENERATED_COORDS`].
fn tex_coord(coord: i32) -> Result<i8, AmetError> {
    if coord >= 0 {
        return i8::try_from(coord).map_err(|_| AmetError::TexCoord(coord));
    }
    usize::try_from(!coord)
        .ok()
        .and_then(|i| GENERATED_COORDS.get(i))
        .copied()
        .ok_or(AmetError::TexCoord(coord))
}

fn word(bytes: &[u8], at: usize) -> Result<u32, AmetError> {
    let end = at.checked_add(4).ok_or(AmetError::OutOfBounds)?;
    let b: [u8; 4] = bytes
        .get(at..end)
        .and_then(|b| b.try_into().ok())
        .ok_or(AmetError::OutOfBounds)?;
    Ok(u32::from_le_bytes(b))
}

fn count(bytes: &[u8], at: usize) -> Result<usize, AmetError> {
    usize::try_from(word(bytes, at)?).map_err(|_| AmetError::OutOfBounds)
}

/// The self-relative target of the offset at `at` holding `rel`.
fn target(at: usize, rel: u32) -> Result<usize, AmetError> {
    #[expect(
        clippy::cast_possible_wrap,
        reason = "a self-relative offset is signed"
    )]
    let rel = rel as i32;
    let at = isize::try_from(at).map_err(|_| AmetError::OutOfBounds)?;
    let rel = isize::try_from(rel).map_err(|_| AmetError::OutOfBounds)?;
    usize::try_from(at.checked_add(rel).ok_or(AmetError::OutOfBounds)?)
        .map_err(|_| AmetError::OutOfBounds)
}

/// Bytes a parse may still read through the tables: entries may all alias one
/// record, which would otherwise be decoded once per entry.
struct Budget(usize);

impl Budget {
    /// [`DECODE_BYTES_PER_FILE_BYTE`] times `bytes`.
    fn for_file(bytes: &[u8]) -> Self {
        Self(bytes.len().saturating_mul(DECODE_BYTES_PER_FILE_BYTE))
    }

    /// Spends `n` words; [`AmetError::DecodeBudget`] once the budget is gone.
    fn charge_words(&mut self, n: usize) -> Result<(), AmetError> {
        let bytes = n.checked_mul(4).ok_or(AmetError::DecodeBudget)?;
        self.0 = self.0.checked_sub(bytes).ok_or(AmetError::DecodeBudget)?;
        Ok(())
    }
}

/// `n` words at the self-relative offset in field `at`, each with its own
/// position (for a second hop).
fn array_at(
    bytes: &[u8],
    b: &mut Budget,
    at: usize,
    n: usize,
) -> Result<Vec<(usize, u32)>, AmetError> {
    b.charge_words(n)?;
    let base = target(at, word(bytes, at)?)?;
    (0..n)
        .map(|i| {
            let p = i
                .checked_mul(4)
                .and_then(|o| base.checked_add(o))
                .ok_or(AmetError::OutOfBounds)?;
            Ok((p, word(bytes, p)?))
        })
        .collect()
}

/// `n` words at the self-relative offset in field `at`.
fn array(bytes: &[u8], b: &mut Budget, at: usize, n: usize) -> Result<Vec<u32>, AmetError> {
    Ok(array_at(bytes, b, at, n)?
        .into_iter()
        .map(|(_, w)| w)
        .collect())
}

#[cfg(test)]
mod tests;
