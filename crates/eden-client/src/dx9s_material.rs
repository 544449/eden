//! A binary material's `DX9S` technique as the D3D9 device draws it: the
//! technique the device picks, and per pass the decoded pixel program with
//! the records the draw contract binds.
//!
//! Plain data: `eden-client` names no `eden-render` type. `eden-cli` maps
//! each pass's [`ps::PixelProgram`] field for field into the renderer's own
//! `eden_render::dx9s::Program` and translates it, as it maps
//! [`crate::part_stages`] into `eden_render::StageMaterial`. The decoded
//! types are re-exported here (the [`crate::cull_mode`] precedent) so that
//! mapping names no `eden-assets` path.

pub use eden_assets::material::dx9s::{Dx9sError, program, ps, vs};

use eden_assets::composite::{TexBlitId, blit_slot_for};
use eden_assets::map::FileId;
use eden_assets::material::MaterialSection;
use eden_assets::model::{MaterialIndex, TextureTable};

/// The shader quality the client defaults to (the device's shader quality;
/// `0` = no technique, `3` = high).
pub const DEFAULT_QUALITY: u8 = 3;

/// The shader quality techniques are picked at ([`shader_quality`]).
static SHADER_QUALITY: std::sync::atomic::AtomicU8 =
    std::sync::atomic::AtomicU8::new(DEFAULT_QUALITY);

/// "Shader Quality" (choice preference 3: Low 1, Medium 2, High 3): the
/// quality every material decoded from here on picks its technique at
/// ([`program::choose_technique`]), as the client's device does when it builds a
/// material. A value past High reads as High.
pub fn set_shader_quality(quality: u32) {
    SHADER_QUALITY.store(
        quality_from_pref(quality),
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// The technique quality for "Shader Quality" `pref`: the pref itself, a
/// value past High read as High.
#[must_use]
pub fn quality_from_pref(pref: u32) -> u8 {
    u8::try_from(pref.min(u32::from(DEFAULT_QUALITY))).unwrap_or(DEFAULT_QUALITY)
}

/// The quality [`set_shader_quality`] last set, [`DEFAULT_QUALITY`] before.
#[must_use]
pub fn shader_quality() -> u8 {
    SHADER_QUALITY.load(std::sync::atomic::Ordering::Relaxed)
}

/// The two device version caps [`program::choose_technique`] compares a
/// technique's needs against: `ps_3_0` / `vs_3_0`. **OURS:** Eden's device
/// runs every program version retail carries (`ps_1_1`..`ps_2_0`), so no technique is skipped for
/// its needs.
pub const DEVICE_CAPS: [u16; 2] = [0x0300, 0x0300];

/// One pass of the picked technique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dx9sPass {
    /// The pass record: render states, stage texcoord keys and transforms,
    /// flags, the cull / quality word.
    pub pass: program::Pass,
    /// Its pixel program, decoded.
    pub pixel: ps::PixelProgram,
    /// The pixel program's named constants, `(name, word)`
    /// ([`program::Shader::constants`]).
    pub constants: Vec<(String, u32)>,
    /// The pass's authored vertex program, tokens and named constants; `None`
    /// for the client's generated one.
    pub vertex: Option<program::Shader>,
    /// Sampler `i`'s record ([`program::Pass::samplers`] resolved).
    pub samplers: Vec<program::SamplerRecord>,
    /// The fixed-function state the device sets for the pass ([`state`]).
    pub state: state::PassState,
}

/// A model material's picked `DX9S` technique with what its draw resolves
/// from the model: the material's texture files by layer (a sampler record's
/// `slot` indexes them, as a `GRSN` layer's texture index does), which of
/// those layers is the prop lightmap plate, and the material flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dx9sTechnique {
    /// The picked technique's passes ([`picked_passes`]).
    pub passes: std::sync::Arc<[Dx9sPass]>,
    /// Layer `k`'s texture `.dat` file id; `None` = no texture.
    pub textures: Vec<Option<u32>>,
    /// Layer `k` is the prop lightmap plate (blit slot 3): a map instance's
    /// own lightmap replaces it.
    pub plates: Vec<bool>,
    /// A layer names blit slot 5, which the client fills with the scene copy a
    /// refraction program (heat haze) samples.
    pub post_surface: bool,
    /// Layer `k` names blit slot 5 ([`Dx9sTechnique::post_surface`]): its
    /// sampler reads the scene copy.
    pub posts: Vec<bool>,
    /// Layer `k`'s composite blit slot when it names a composited one
    /// (`is_composited`: 0..=2): where a character's atlas fills that slot,
    /// the layer samples the atlas instead of its file
    /// (`crate::geometry::material::layer_slot`).
    pub blits: Vec<Option<u8>>,
    /// Layer `k` names blit slot 4, the environment cube a
    /// player model's blit array always fills (the map's cube 1, file
    /// [`ENVIRONMENT_CUBE_FALLBACK`] without one; [`ENVIRONMENT_CUBE_SLOT`]);
    /// its sampler reads that cube, not the layer's own texture.
    pub env_cubes: Vec<bool>,
    /// The model material's flags (record word 0).
    pub material_flags: u32,
    /// Per pass, per stage: the model texture-animation channel its
    /// `grTexTrans<stage>` reads: `table[e & 0xFF]` of the material's
    /// UV-animation table, none for `-1` or past the table.
    pub stage_channels: Vec<Vec<Option<u8>>>,
    /// The material's named constants (its slice of the binary section's table
    /// that `eden_assets` calls the texture table): what animation writes into
    /// the model's constant array for this material's submodels.
    pub constants: Vec<MaterialConstant>,
    /// The material's `.amat` file id (a model effect's key).
    pub amat_file: Option<u32>,
    /// The model's animation tracks the material's constants read by id: a
    /// prop's only route to them when its stage program was refused.
    pub anims: Option<crate::part_stages::UvAnims>,
    /// The material's UV-animation table resolved to slots
    /// (`part_stages::uv_channel`; `None` = an unanimated slot), for a
    /// replacement's stage channels.
    pub uv_table: Vec<Option<u8>>,
}

impl Dx9sTechnique {
    /// This material rebuilt from a model effect's replacement `.amat`:
    /// `passes` (its picked technique), `layers` replacing the layer list — an
    /// own layer keeps that layer's texture (and plate), a named one takes
    /// `named(index)`'s file. The UV-animation table and the material record
    /// (flags, constants) stay the material's.
    #[must_use]
    pub fn replaced(
        &self,
        passes: std::sync::Arc<[Dx9sPass]>,
        layers: &[eden_assets::material::amet::BinaryEffectLayer],
        named: &dyn Fn(u32) -> Option<u32>,
    ) -> Self {
        use eden_assets::material::amet::BinaryEffectLayer;
        let own = |index: u32| usize::try_from(index).ok();
        let textures = layers
            .iter()
            .map(|layer| match *layer {
                BinaryEffectLayer::Own(i) => {
                    own(i).and_then(|i| self.textures.get(i)).copied().flatten()
                }
                BinaryEffectLayer::Named(i) => named(i),
            })
            .collect();
        let plates = layers
            .iter()
            .map(|layer| match *layer {
                BinaryEffectLayer::Own(i) => own(i)
                    .and_then(|i| self.plates.get(i))
                    .copied()
                    .unwrap_or(false),
                BinaryEffectLayer::Named(_) => false,
            })
            .collect();
        let posts = layers
            .iter()
            .map(|layer| match *layer {
                BinaryEffectLayer::Own(i) => own(i)
                    .and_then(|i| self.posts.get(i))
                    .copied()
                    .unwrap_or(false),
                BinaryEffectLayer::Named(_) => false,
            })
            .collect();
        let blits = layers
            .iter()
            .map(|layer| match *layer {
                BinaryEffectLayer::Own(i) => {
                    own(i).and_then(|i| self.blits.get(i)).copied().flatten()
                }
                BinaryEffectLayer::Named(_) => None,
            })
            .collect();
        let env_cubes = layers
            .iter()
            .map(|layer| match *layer {
                BinaryEffectLayer::Own(i) => own(i)
                    .and_then(|i| self.env_cubes.get(i))
                    .copied()
                    .unwrap_or(false),
                BinaryEffectLayer::Named(_) => false,
            })
            .collect();
        Self {
            stage_channels: stage_channels(&passes, &self.uv_table),
            passes,
            textures,
            plates,
            post_surface: self.post_surface,
            posts,
            blits,
            env_cubes,
            material_flags: self.material_flags,
            constants: self.constants.clone(),
            amat_file: self.amat_file,
            anims: self.anims.clone(),
            uv_table: self.uv_table.clone(),
        }
    }

    /// Whether a pass scales what it draws by the alpha of `grModelColor`.
    #[must_use]
    pub fn fades_by_model_colour(&self) -> bool {
        /// `.wwww`.
        const ALPHA: [u8; 4] = [3; 4];
        self.passes.iter().any(|pass| {
            let named = |(name, _): &&(String, u32)| {
                constants::engine_id(name) == Some(constants::GR_MODEL_COLOR)
            };
            let Some((_, word)) = pass.constants.iter().find(named) else {
                return false;
            };
            let mut read = pass.pixel.instructions.iter().flat_map(|i| &i.src);
            read.any(|src| {
                src.reg.file == ps::RegFile::Const
                    && u32::from(src.reg.index) == word & 0xFFFF
                    && src.swizzle == ALPHA
            })
        })
    }
}

/// Per pass, per stage, the UV-animation channel `table[e & 0xFF]` its
/// `grTexTrans<stage>` reads.
fn stage_channels(passes: &[Dx9sPass], table: &[Option<u8>]) -> Vec<Vec<Option<u8>>> {
    passes
        .iter()
        .map(|pass| {
            pass.pass
                .stage_transforms
                .iter()
                .map(|&e| {
                    (e != NO_STAGE_TRANSFORM)
                        .then(|| usize::try_from(e & 0xFF).ok())
                        .flatten()
                        .and_then(|at| table.get(at).copied().flatten())
                })
                .collect()
        })
        .collect()
}

/// One binary material constant record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialConstant {
    /// The constant's name, as a pixel program's table names it.
    pub name: String,
    /// The record's flags: the track kind and clock
    /// (`eden_assets::animation::constant_anim`).
    pub flags: u32,
    /// The skeleton track it reads, by that track's id.
    pub track_id: u32,
}

/// A pass's "no transform" entry.
const NO_STAGE_TRANSFORM: u32 = u32::MAX;

/// The identity texture transform (`UvAffine` layout).
const IDENTITY_AFFINE: [f32; 6] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];

/// The rows `dx9s.vert` reads per stage: `grTexTrans<k>`'s first two.
pub type TexTransRows = [[f32; 4]; 16];

impl Dx9sTechnique {
    /// Pass `pass`'s `grTexTrans` rows this frame, channel `slot`'s matrix
    /// from `affine(slot)` (`None` = not animated: identity); `None` when no
    /// stage of the pass reads an animated channel.
    #[must_use]
    pub fn tex_trans(
        &self,
        pass: usize,
        affine: impl Fn(u8) -> Option<[f32; 6]>,
    ) -> Option<TexTransRows> {
        let mut rows: TexTransRows = [[0.0; 4]; 16];
        let mut any = false;
        for (k, pair) in rows.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let matrix = self
                .stage_channels
                .get(pass)
                .and_then(|stages| stages.get(k).copied().flatten())
                .and_then(&affine);
            any |= matrix.is_some();
            // `u' = m0 u + m1 v + m2`, `v' = m3 u + m4 v + m5` (`UvAffine`).
            let [uu, uv, ut, vu, vv, vt] = matrix.unwrap_or(IDENTITY_AFFINE);
            *pair = [[uu, uv, ut, 0.0], [vu, vv, vt, 0.0]];
        }
        any.then_some(rows)
    }
}

/// Model material `index`'s [`Dx9sTechnique`]: a binary material whose
/// `.amat` (`binary_amats`, by binary index) has a picked technique, with
/// its layers' texture files (`textures`, the model's table) and plates;
/// its UV-animation table resolved to `uv_anims`' channels by id
/// (`part_stages::uv_channel`).
pub(crate) fn technique(
    materials: Option<&MaterialSection>,
    textures: Option<&TextureTable<'_>>,
    binary_amats: &[crate::geometry::BinaryAmat],
    (index, uv_anims): (MaterialIndex, Option<&crate::part_stages::UvAnims>),
) -> Option<Dx9sTechnique> {
    let section = materials?;
    let j = usize::from(index.0).checked_sub(section.layered.materials.len())?;
    let material = section.binary.materials.get(j)?;
    let amat = binary_amats.get(j)?;
    let passes = amat.dx9s.clone()?;
    let own = section.binary.layers_of(material);
    let table: Vec<Option<u8>> = crate::part_stages::binary_uv_table(section, j)
        .into_iter()
        .map(|entry| crate::part_stages::uv_channel(entry, uv_anims))
        .collect();
    let stage_channels = stage_channels(&passes, &table);
    Some(Dx9sTechnique {
        anims: uv_anims.cloned(),
        amat_file: amat.file,
        uv_table: table,
        stage_channels,
        passes,
        textures: own
            .iter()
            .map(|layer| textures?.file_id(layer.texture.index).map(FileId::get))
            .collect(),
        plates: own
            .iter()
            .map(|layer| blit_slot_for(layer.combine) == Some(TexBlitId::Slot3))
            .collect(),
        post_surface: own
            .iter()
            .any(|layer| blit_slot_for(layer.combine) == Some(TexBlitId::Slot5)),
        posts: own
            .iter()
            .map(|layer| blit_slot_for(layer.combine) == Some(TexBlitId::Slot5))
            .collect(),
        blits: own
            .iter()
            .map(|layer| composited_blit(layer.combine))
            .collect(),
        env_cubes: own
            .iter()
            .map(|layer| blit_slot_for(layer.combine) == Some(TexBlitId::EnvironmentCube))
            .collect(),
        material_flags: material.flags.word0,
        constants: section
            .binary
            .textures_of(material)
            .iter()
            .filter_map(|entry| {
                Some(MaterialConstant {
                    name: section.binary.name_str(entry)?.to_owned(),
                    flags: entry.unknown_0,
                    track_id: entry.unknown_1,
                })
            })
            .collect(),
    })
}

/// Model material `index`'s technique when it is a LAYERED material the
/// client draws with a fixed pixel program
/// (`crate::layered_ps`): that technique's passes under latch `mod2x`, with the
/// layers' texture files in layer order.
pub(crate) fn layered_technique(
    materials: Option<&MaterialSection>,
    textures: Option<&TextureTable<'_>>,
    (index, uv_anims): (MaterialIndex, Option<&crate::part_stages::UvAnims>),
    mod2x: bool,
) -> Option<Dx9sTechnique> {
    let section = materials?;
    let material = section.layered.materials.get(usize::from(index.0))?;
    let own = section.layered.layers_of(material);
    let ops: Vec<u32> = own.iter().map(|layer| layer.raw_op.get()).collect();
    let built = crate::layered_ps::technique_for(material, &ops, mod2x)?;
    let blit = |layer: &eden_assets::material::layered::LayeredLayer| blit_slot_for(layer.combine);
    Some(Dx9sTechnique {
        anims: uv_anims.cloned(),
        amat_file: None,
        uv_table: Vec::new(),
        stage_channels: Vec::new(),
        passes: built.passes.clone(),
        textures: own
            .iter()
            .map(|layer| textures?.file_id(layer.texture.index).map(FileId::get))
            .collect(),
        plates: own
            .iter()
            .map(|layer| blit(layer) == Some(TexBlitId::Slot3))
            .collect(),
        post_surface: own
            .iter()
            .any(|layer| blit(layer) == Some(TexBlitId::Slot5)),
        posts: own
            .iter()
            .map(|layer| blit(layer) == Some(TexBlitId::Slot5))
            .collect(),
        blits: own
            .iter()
            .map(|layer| composited_blit(layer.combine))
            .collect(),
        env_cubes: own
            .iter()
            .map(|layer| blit(layer) == Some(TexBlitId::EnvironmentCube))
            .collect(),
        material_flags: material.flags.word0,
        constants: Vec::new(),
    })
}

/// The environment cube a player model's blit slot 4 takes when the map
/// has no cube map: character select, and a world map without a cube
/// sample ([`Dx9sTechnique::env_cubes`]). File `296939`, named by the
/// two-unit file name `0x8CEA 0x0104`.
pub const ENVIRONMENT_CUBE_FALLBACK: u32 = crate::eula::file_id_from_name(0x8CEA, 0x0104);

/// The key a scene's cube table holds the current map's environment cube
/// under (`crate::map_content::shiny::environment_cube`); a slot-4 layer reads it,
/// else [`ENVIRONMENT_CUBE_FALLBACK`]. Not a `.dat` id.
pub const ENVIRONMENT_CUBE_SLOT: u32 = u32::MAX;

/// A layer's composite blit slot when it is one a character's atlas can
/// fill ([`Dx9sTechnique::blits`]).
fn composited_blit(combine: eden_assets::material::types::CombineOp) -> Option<u8> {
    blit_slot_for(combine)
        .filter(|slot| eden_assets::composite::is_composited(*slot))
        .and_then(|slot| u8::try_from(slot.index()).ok())
}

/// Why a material's `DX9S` technique cannot be drawn by a translated program.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Dx9sDrawError {
    /// The chunk was refused (the client refuses the whole material).
    #[error("the DX9S chunk was refused: {0}")]
    Read(#[from] Dx9sError),
    /// A pass names a pixel program or sampler record past its table.
    #[error("pass {pass} names a record past its table")]
    Index {
        /// The pass.
        pass: usize,
    },
    /// A pass's pixel program is not a pixel program, or the decoder refused
    /// it.
    #[error("pass {pass}'s pixel program was refused: {} at token {} ({:#x})", .refusal.reason.name(), .refusal.at, .refusal.value)]
    Decode {
        /// The pass.
        pass: usize,
        /// The decoder's refusal.
        refusal: ps::PsRefusal,
    },
    /// A pass sets a render or sampler state the draw does not read.
    #[error("pass {pass} sets a state the draw does not read: {state:?}")]
    State {
        /// The pass.
        pass: usize,
        /// The state.
        state: state::UnreadState,
    },
}

/// The technique the D3D9 device draws `amat` with at `quality` on a device
/// with `caps`, pass by pass; `Ok(None)` without a `DX9S` chunk or without a
/// technique (quality `0`, or none to pick).
///
/// # Errors
///
/// [`Dx9sDrawError`] for a refused chunk, a dangling index, a refused pixel
/// program or a state the draw does not read; nothing partial is returned.
pub fn picked_passes(
    amat: &[u8],
    quality: u8,
    caps: [u16; 2],
) -> Result<Option<Vec<Dx9sPass>>, Dx9sDrawError> {
    let Some(material) = program::read(amat)? else {
        return Ok(None);
    };
    let Some(technique) = program::choose_technique(&material.techniques, quality, caps)
        .and_then(|i| material.techniques.get(i))
    else {
        return Ok(None);
    };
    technique
        .passes
        .iter()
        .enumerate()
        .map(|(i, pass)| resolve(&material, i, pass))
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// One pass's records, resolved and decoded.
fn resolve(
    material: &program::Dx9sMaterial,
    i: usize,
    pass: &program::Pass,
) -> Result<Dx9sPass, Dx9sDrawError> {
    let index = |n: u32| usize::try_from(n).ok();
    let shader = index(pass.pixel_shader)
        .and_then(|n| material.shaders.get(n))
        .ok_or(Dx9sDrawError::Index { pass: i })?;
    let pixel =
        ps::decode(&shader.tokens).map_err(|refusal| Dx9sDrawError::Decode { pass: i, refusal })?;
    let samplers = pass
        .samplers
        .iter()
        .map(|&n| index(n).and_then(|n| material.samplers.get(n)).cloned())
        .collect::<Option<Vec<_>>>()
        .ok_or(Dx9sDrawError::Index { pass: i })?;
    let state = state::pass_state(pass, &samplers)
        .map_err(|state| Dx9sDrawError::State { pass: i, state })?;
    let vertex = pass
        .vertex_shader
        .and_then(index)
        .and_then(|n| material.shaders.get(n))
        .cloned();
    Ok(Dx9sPass {
        pass: pass.clone(),
        pixel,
        constants: shader.constants.clone(),
        vertex,
        samplers,
        state,
    })
}

pub mod constants;
pub mod shader_flags;
pub mod state;

#[cfg(test)]
mod tests;
