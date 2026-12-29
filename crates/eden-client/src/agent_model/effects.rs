//! Model effects on agents: the hover highlight and the damage flash as the
//! client draws them — layers out of the effect table appended to every
//! layered material of the agent's root instance (the model's effect add
//! → the geometry's layered material build).
//!
//! The hover and damage effects' records: key 5 appends a solid `0xC8C8C8` at
//! op 14 (MODULATE2X), key 8 a solid `0x300000` at op 3 (ADD), each after the
//! base layers' lit result. `eden_assets::material::amet` parses the table.

pub use eden_assets::material::amet::BinaryEffect;
use eden_assets::material::amet::{AMET_FILE_ID, Amet, AmetError, EffectTexture};
pub use eden_assets::material::amet::{EFFECT_DAMAGE, EFFECT_HOVER, effect_key};
use eden_assets::material::stages::StageTexCoord;
use eden_store::AssetSource;

use crate::part_stages::AppendedLayer;

/// The texture key of solid colour `i` is `SOLID_TEXTURE_KEY + i`: above
/// every archive file id (`0x7FFFF` and below), so it shares the draw's
/// file-id map without a collision.
pub const SOLID_TEXTURE_KEY: u32 = 0xFFFF_0000;

/// The solid texture's side (4x4).
pub const SOLID_TEXTURE_SIDE: u32 = 4;

/// The loaded effect table.
#[derive(Debug, Clone, Default)]
pub struct ModelEffects {
    amet: Amet,
}

/// Why the effect table did not load.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ModelEffectsError {
    /// The file would not fetch.
    #[error("fetch {AMET_FILE_ID:#x}: {0}")]
    Fetch(String),
    /// It would not parse.
    #[error(transparent)]
    Parse(#[from] AmetError),
}

impl ModelEffects {
    /// Loads the archive file `0x325AF` from `source`.
    ///
    /// # Errors
    ///
    /// Any [`ModelEffectsError`].
    pub fn load(source: &dyn AssetSource) -> Result<Self, ModelEffectsError> {
        let id = eden_core::AssetId::from_raw(u64::from(AMET_FILE_ID));
        let bytes = eden_store::block_on(source.fetch(eden_store::FetchRequest::one_off(id)))
            .map_err(|error| ModelEffectsError::Fetch(error.to_string()))?
            .bytes;
        Ok(Self {
            amet: Amet::parse(&bytes)?,
        })
    }

    /// Effect `key`'s layered-effect flags (bit 0:
    /// the effect colour); 0 for "no effect found".
    #[must_use]
    pub fn appended_flags(&self, key: u32) -> u32 {
        self.amet.layered(key).map_or(0, |effect| effect.flags)
    }

    /// The layers effect `key` appends, each texture as its draw key (a
    /// solid colour's [`SOLID_TEXTURE_KEY`] slot, a named texture's file
    /// id); empty for "no effect found".
    #[must_use]
    pub fn appended(&self, key: u32) -> Vec<AppendedLayer> {
        let Some(effect) = self.amet.layered(key) else {
            return Vec::new();
        };
        effect
            .layers
            .iter()
            .map(|layer| AppendedLayer {
                op: layer.op,
                tex_flags: layer.tex_flags.bits(),
                tex_coord: if layer.tex_coord >= 0 {
                    StageTexCoord::Uv(layer.tex_coord.unsigned_abs().into())
                } else {
                    StageTexCoord::Generated(layer.tex_coord)
                },
                texture: match layer.texture {
                    EffectTexture::Solid(i) => SOLID_TEXTURE_KEY.checked_add(i),
                    EffectTexture::Named(i) => self.amet.named(i),
                    EffectTexture::None => None,
                },
            })
            .collect()
    }

    /// Effect `key`'s replacement for the binary material from `.amat` file
    /// `amat` (`None`: the client keeps a fallback; Eden keeps the material).
    #[must_use]
    pub fn binary(&self, key: u32, amat: u32) -> Option<BinaryEffect> {
        self.amet.binary(key, amat).unwrap_or_else(|error| {
            tracing::warn!(key, amat, %error, "model effect record will not decode");
            None
        })
    }

    /// Named texture `index`'s `.dat` file id.
    #[must_use]
    pub fn named(&self, index: u32) -> Option<u32> {
        self.amet.named(index)
    }

    /// Every solid colour key [`ModelEffects::appended`] can name for `key`,
    /// with its 4x4 RGBA8 texels.
    #[must_use]
    pub fn solid_textures(&self, key: u32) -> Vec<(u32, Vec<u8>)> {
        let Some(effect) = self.amet.layered(key) else {
            return Vec::new();
        };
        effect
            .layers
            .iter()
            .filter_map(|layer| match layer.texture {
                EffectTexture::Solid(i) => Some((
                    SOLID_TEXTURE_KEY.checked_add(i)?,
                    solid_texels(self.amet.colour(i)?),
                )),
                EffectTexture::Named(_) | EffectTexture::None => None,
            })
            .collect()
    }
}

/// The picked `DX9S` technique of `.amat` file `amat` (a binary effect's
/// replacement), as a model's material picks its own
/// (`crate::dx9s_material::picked_passes`); `None` when it will not fetch,
/// parse or pick.
#[must_use]
pub fn load_passes(
    source: &dyn AssetSource,
    amat: u32,
) -> Option<std::sync::Arc<[crate::dx9s_material::Dx9sPass]>> {
    let id = eden_core::AssetId::from_raw(u64::from(amat));
    let bytes = eden_store::block_on(source.fetch(eden_store::FetchRequest::one_off(id)))
        .ok()?
        .bytes;
    crate::dx9s_material::picked_passes(
        &bytes,
        crate::dx9s_material::shader_quality(),
        crate::dx9s_material::DEVICE_CAPS,
    )
    .ok()
    .flatten()
    .map(std::sync::Arc::from)
}

/// `0xAARRGGBB` as the solid texture build leaves it: RGB through one DXT
/// endpoint (the solid-colour DXT encode, RGB565) and back with
/// the decoder's bit replication; alpha exact (format 15 or 19).
#[must_use]
pub fn solid_rgba(colour: u32) -> [u8; 4] {
    let [blue, green, red, alpha] = colour.to_le_bytes();
    let five = |value: u8| {
        let field = value >> 3;
        (field << 3) | (field >> 2)
    };
    let six = |value: u8| {
        let field = value >> 2;
        (field << 2) | (field >> 4)
    };
    [five(red), six(green), five(blue), alpha]
}

/// [`SOLID_TEXTURE_SIDE`]² texels of `colour`.
fn solid_texels(colour: u32) -> Vec<u8> {
    let side = usize::try_from(SOLID_TEXTURE_SIDE).unwrap_or(0);
    solid_rgba(colour).repeat(side.saturating_mul(side))
}

#[cfg(test)]
mod tests {
    use super::solid_rgba;

    /// **The hover's `0xFFC8C8C8` lands as the DXT endpoint's 206/203/206**,
    /// not the authored 200: RGB565 with the decoder's replication. Fails if
    /// the byte order is read as RGBA or the 565 step is skipped.
    #[test]
    fn a_solid_colour_goes_through_rgb565() {
        assert_eq!(solid_rgba(0xFFC8_C8C8), [206, 203, 206, 255]);
        assert_eq!(solid_rgba(0xFF30_0000), [49, 0, 0, 255]);
    }
}
