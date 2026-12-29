//! The vertex stage a translated pass draws with: `shaders/dx9s.vert`, the
//! vertex shader for the retail stage-key vocabulary, and the per-pass block
//! it reads.
//!
//! The shader switches per stage on the raw key, so the vocabulary is closed
//! HERE: [`stage_keys`] refuses every key the shader does not implement, and
//! [`lighting`] every lighting request, before anything is uploaded. A refused
//! pass falls back to the hand-written path; nothing is zero-filled.

use vulkano::{buffer::BufferContents, shader::EntryPoint};

use crate::{
    device::RenderDevice,
    error::RenderError,
    mesh::{Blend, BlendFactor},
};

/// `dx9s.vert`, the record form (`super::record`; its
/// only build), compiled by the `build-shaders` example.
pub(super) const DX9S_RECORD_VERT: &[u8] = include_bytes!("../../shaders/dx9s_record.vert.spv");

/// `dx9s.vert`'s module on `device` and its entry point (a checked-in
/// artefact: `crate::shaders::entry_point`'s safety argument).
///
/// # Errors
///
/// [`RenderError::Vulkan`] if vulkano refuses the module.
pub fn entry_point(device: &RenderDevice) -> Result<EntryPoint, RenderError> {
    crate::shaders::entry_point(device.device(), "dx9s_record.vert", DX9S_RECORD_VERT)
}

/// The stages a pass may name (more than 7 refused); the block holds eight,
/// `t0..t7`.
pub const MAX_STAGES: usize = 7;
/// The mesh UV sets the vertex layout carries (`mesh.rs`: sets 0..3).
pub const MESH_UV_INPUTS: u32 = 4;
/// The directional lights the rig carries (`LightRig` key and fill).
pub const MAX_DIRECTIONAL: u32 = 2;

/// A stage without a coordinate.
pub const KEY_NONE: u32 = u32::MAX;
/// The vector kind: `0..=7` a mesh UV set, then the generated vectors.
pub const KEY_KIND: u32 = 0xF;
/// The space's position, `(key >> 4) & 0xF`.
pub const KEY_SPACE_SHIFT: u32 = 4;
/// The space: 0 object, 1 tangent, 2 view, 3 world.
pub const KEY_SPACE: u32 = 0xF;
/// Store `.xyz` instead of `.xy`.
pub const KEY_XYZ: u32 = 0x200;
/// `u = 0.5 x + 0.5`, `v = -0.5 y + 0.5`, then `.xy`.
pub const KEY_BIAS: u32 = 0x400;
/// Reflect about the space's normal.
pub const KEY_REFLECT: u32 = 0x2000;
/// Texture transform `k` on `(x, y, 1, 1)`, two rows, then `.xy`.
pub const KEY_TRANSFORM_2: u32 = 0x8000;
/// The vector goes to the next colour output as `0.5 V + 0.5`, and takes no
/// texcoord slot.
pub const KEY_COLOUR_OUT: u32 = 0x2_0000;
/// With [`KEY_COLOUR_OUT`]: the vector swizzled `.wyzx` first.
pub const KEY_COLOUR_WYZX: u32 = 0x4_0000;
/// Every bit [`stage_keys`] accepts.
const KEY_ACCEPTED: u32 = KEY_KIND
    | KEY_SPACE << KEY_SPACE_SHIFT
    | KEY_XYZ
    | KEY_BIAS
    | KEY_REFLECT
    | KEY_TRANSFORM_2
    | KEY_COLOUR_OUT
    | KEY_COLOUR_WYZX;
/// The vertex colour outputs a pass can write, `oD0` / `oD1`.
const COLOUR_OUTPUTS: usize = 2;

/// Four keys per `uvec4` row of the block: `keys[k >> 2][k & 3]`.
const ROW_SHIFT: usize = 2;
const LANE: usize = 3;

/// The highest UV-set kind.
const KIND_UV_LAST: u32 = 7;
const KIND_EYE: u32 = 8;
const KIND_HALF_ANGLE: u32 = 9;
const KIND_LIGHT: u32 = 0xA;
const KIND_NORMAL: u32 = 0xB;
const SPACE_OBJECT: u32 = 0;
const SPACE_TANGENT: u32 = 1;
const SPACE_VIEW: u32 = 2;
const SPACE_WORLD: u32 = 3;

/// The lighting request: write `oD0`.
pub const LIGHT_OD0: u32 = 1;
/// Write `oD1`, and split the lights (dual).
pub const LIGHT_OD1: u32 = 2;
/// Multiply every `N·L` by `N·V` instead of clamping it.
pub const LIGHT_N_DOT_V: u32 = 4;
/// Wrap each directional `N·L` to `(0.5 N·L + 0.5)²`.
pub const LIGHT_WRAP: u32 = 8;
/// Halve the colour outputs, mod2x (set for a mod2x shader).
pub const LIGHT_HALVE: u32 = 0x10;
/// Every bit [`lighting`] accepts.
const LIGHT_ACCEPTED: u32 = LIGHT_OD0 | LIGHT_OD1 | LIGHT_N_DOT_V | LIGHT_WRAP | LIGHT_HALVE;

/// `config.w`: the declaration carries a normal.
const CONFIG_HAS_NORMAL: u32 = 0x100;
/// `config.w`: the declaration carries the tangent frame.
const CONFIG_HAS_FRAME: u32 = 0x200;
/// The props' screen AO, `config.w`: no screen AO (`dx9s.vert` `CONFIG_NO_AO`).
const CONFIG_NO_AO: u32 = 0x400;

/// `config` with `CONFIG_NO_AO` when `blend` multiplies
/// the destination (`DESTCOLOR` x `ZERO` / `SRCCOLOR`, or `ZERO` x
/// `SRCCOLOR`). Such a pass re-draws over a pixel that already took the AO,
/// which would enter squared: the decal gate.
#[must_use]
pub fn ao_config(config: [u32; 4], blend: Option<Blend>) -> [u32; 4] {
    let modulates = blend.is_some_and(multiplies);
    let [x, y, z, w] = config;
    [x, y, z, if modulates { w | CONFIG_NO_AO } else { w }]
}

/// Whether `blend` multiplies what is behind.
pub(crate) const fn multiplies(blend: Blend) -> bool {
    matches!(
        (blend.src, blend.dst),
        (
            BlendFactor::DestColour,
            BlendFactor::Zero | BlendFactor::SrcColour
        ) | (BlendFactor::Zero, BlendFactor::SrcColour)
    )
}

/// `config.w`: the part's passes are multiplied with each other (`dx9s.vert`
/// `CONFIG_LAYERED`), so none of them is the colour that is seen and a fire's
/// light does not roll off toward white in them.
pub(crate) const CONFIG_LAYERED: u32 = 0x4000;

/// The props' weather, `config.w`: no weather on the pass's colour
/// (`dx9s.vert` `CONFIG_NO_SURFACE`).
const CONFIG_NO_SURFACE: u32 = 0x800;

/// `config` with `CONFIG_NO_SURFACE` when the pass
/// does not write the surface's own lit colour: a modulate re-draw or an
/// additive glow would take the weather twice or add it to what is behind.
/// Blended props get wet too: an
/// over-blended pass (`SRCALPHA` x `INVSRCALPHA`, a see-through layer) does
/// write it and takes the weather on its colour, its alpha untouched
/// (`mesh.frag`'s rule: its haze rows wet, its additive and decal rows dry).
#[must_use]
pub fn surface_config(config: [u32; 4], blend: Option<Blend>) -> [u32; 4] {
    let own_colour = blend.is_none_or(|b| {
        matches!(
            (b.src, b.dst),
            (BlendFactor::SrcAlpha, BlendFactor::InvSrcAlpha)
        )
    });
    let [x, y, z, w] = config;
    [x, y, z, if own_colour { w } else { w | CONFIG_NO_SURFACE }]
}

/// The sun's shadow, `config.w`: the pixel program reads it
/// (`dx9s.vert` `CONFIG_READS_SUN`).
const CONFIG_READS_SUN: u32 = 0x1000;

/// `config` with `CONFIG_READS_SUN` when the pixel program `reads_sun`
/// ([`super::Options::sun`]): the fragment stage then looks the sun's shadow up at
/// every pixel, not only where the light it takes needs it.
#[must_use]
pub fn sun_config(config: [u32; 4], reads_sun: bool) -> [u32; 4] {
    let [x, y, z, w] = config;
    [x, y, z, if reads_sun { w | CONFIG_READS_SUN } else { w }]
}

/// Painted light, `config.w` (`dx9s.vert` `CONFIG_PAINTED`).
const CONFIG_PAINTED: u32 = 0x2000;

/// `config` with `CONFIG_PAINTED` when the pass's light is `painted` into its
/// textures ([`super::Translated::paints_light`]): the vertex stage then
/// writes the light its colour is scaled by.
#[must_use]
pub fn painted_config(config: [u32; 4], painted: bool) -> [u32; 4] {
    let [x, y, z, w] = config;
    [x, y, z, if painted { w | CONFIG_PAINTED } else { w }]
}

/// Why a stage key is not drawn by `dx9s.vert`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum KeyRefusal {
    /// More stages than a pass may carry.
    #[error("{0} stages, more than a pass carries")]
    Stages(usize),
    /// A bit outside the supported vocabulary (`0x100`, `0x10000`, `0x20000`, …).
    #[error("stage {stage}: key {key:#x} sets an unsupported bit")]
    Bits {
        /// The stage.
        stage: usize,
        /// The key.
        key: u32,
    },
    /// A tangent-space vector on a mesh that carries no tangent frame.
    #[error("stage {stage}: key {key:#x} is tangent space and the mesh has no frame")]
    TangentSpace {
        /// The stage.
        stage: usize,
        /// The key.
        key: u32,
    },
    /// A UV set the mesh carries but Eden's vertex layout does not (`>= 4`).
    #[error("stage {stage}: key {key:#x} names a UV set past the layout's four")]
    UvSet {
        /// The stage.
        stage: usize,
        /// The key.
        key: u32,
    },
    /// A kind / space `dx9s.vert` does not support.
    #[error("stage {stage}: key {key:#x} is not supported")]
    Unsupported {
        /// The stage.
        stage: usize,
        /// The key.
        key: u32,
    },
    /// More colour-output stages than `oD0` / `oD1`.
    #[error("{0} colour-output stages, more than oD0 and oD1")]
    ColourOutputs(usize),
}

/// Why a lighting request is not drawn by `dx9s.vert`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LightingRefusal {
    /// A request bit the generator does not read.
    #[error("lighting request {0:#x} sets an unsupported bit")]
    Bits(u32),
    /// The program reads a colour the request does not write.
    #[error("the program reads v{0}, which the lighting request does not write")]
    Unwritten(u16),
}

/// The keys of a pass's stages, validated, as `dx9s.vert`'s block holds them.
/// `uv_sets` is the mesh's UV set count, `frame` whether it carries the
/// tangent frame.
///
/// # Errors
///
/// The first [`KeyRefusal`].
pub fn stage_keys(keys: &[u32], uv_sets: u32, frame: bool) -> Result<[[u32; 4]; 2], KeyRefusal> {
    if keys.len() > MAX_STAGES {
        return Err(KeyRefusal::Stages(keys.len()));
    }
    let colours = colour_stages(keys);
    if colours > COLOUR_OUTPUTS {
        return Err(KeyRefusal::ColourOutputs(colours));
    }
    let mut out = [[KEY_NONE; 4]; 2];
    for (stage, &key) in keys.iter().enumerate() {
        check_key(stage, key, uv_sets, frame)?;
        if let Some(slot) = out
            .get_mut(stage >> ROW_SHIFT)
            .and_then(|row| row.get_mut(stage & LANE))
        {
            *slot = key;
        }
    }
    Ok(out)
}

/// How many stages write a colour output instead of a texcoord.
fn colour_stages(keys: &[u32]) -> usize {
    keys.iter()
        .filter(|&&key| key != KEY_NONE && key & KEY_COLOUR_OUT != 0)
        .count()
}

/// The colours the stages write (bit `#` = `oD#`, in stage order).
fn stage_colours(keys: &[u32]) -> u16 {
    (0..colour_stages(keys).min(COLOUR_OUTPUTS)).fold(0, |mask, v| mask | 1 << v)
}

fn check_key(stage: usize, key: u32, uv_sets: u32, frame: bool) -> Result<(), KeyRefusal> {
    if key == KEY_NONE {
        return Ok(());
    }
    if key & !KEY_ACCEPTED != 0 {
        return Err(KeyRefusal::Bits { stage, key });
    }
    let kind = key & KEY_KIND;
    let space = key >> KEY_SPACE_SHIFT & KEY_SPACE;
    let unsupported = KeyRefusal::Unsupported { stage, key };
    // `.wyzx` only means something on a colour output; its `.w` lane is known
    // for the tangent-space arms alone (their `rsq`).
    if key & KEY_COLOUR_WYZX != 0 && (key & KEY_COLOUR_OUT == 0 || space != SPACE_TANGENT) {
        return Err(unsupported);
    }
    if kind <= KIND_UV_LAST {
        // No retail UV key names a space or a reflect.
        if space != SPACE_OBJECT || key & KEY_REFLECT != 0 {
            return Err(unsupported);
        }
        if kind >= MESH_UV_INPUTS && kind < uv_sets {
            return Err(KeyRefusal::UvSet { stage, key });
        }
        return Ok(());
    }
    if space == SPACE_TANGENT {
        if !frame && kind != KIND_NORMAL {
            return Err(KeyRefusal::TangentSpace { stage, key });
        }
        return match kind {
            KIND_EYE | KIND_HALF_ANGLE | KIND_LIGHT | KIND_NORMAL => Ok(()),
            _ => Err(unsupported),
        };
    }
    if key & KEY_COLOUR_OUT != 0 {
        return Err(unsupported);
    }
    match (kind, space) {
        (KIND_EYE | KIND_NORMAL, SPACE_VIEW | SPACE_WORLD) | (KIND_HALF_ANGLE, SPACE_WORLD) => {
            Ok(())
        }
        _ => Err(unsupported),
    }
}

/// The lighting request, validated against the colours the program reads
/// (`Translated::colours`, bit `#` = `v#`).
///
/// # Errors
///
/// A [`LightingRefusal`].
pub fn lighting(request: u32, colours: u16) -> Result<u32, LightingRefusal> {
    if request & !LIGHT_ACCEPTED != 0 {
        return Err(LightingRefusal::Bits(request));
    }
    for (v, bit) in [(0_u16, LIGHT_OD0), (1, LIGHT_OD1)] {
        if colours >> v & 1 != 0 && request & bit == 0 {
            return Err(LightingRefusal::Unwritten(v));
        }
    }
    Ok(request)
}

/// `dx9s.vert`'s per-pass block, a [`super::record::PassRecord`]'s
/// `vertex` (`std430`).
#[derive(Debug, Clone, Copy, PartialEq, BufferContents)]
#[repr(C)]
pub struct VertexUniform {
    /// Stage `k`'s key at `[k / 4][k % 4]` ([`stage_keys`]).
    pub keys: [[u32; 4]; 2],
    /// `x` stage count, `y` the mesh's UV sets, `z` the lighting request
    /// ([`lighting`]), `w` the directional count `| 0x100` with a normal.
    pub config: [u32; 4],
    /// Texture transform `k`'s first two rows at `[2k]`, `[2k + 1]`.
    pub tex_trans: [[f32; 4]; 16],
    /// An authored vertex program's uniform slots
    /// ([`super::vs::ConstantSource::Uniform`]); unread by `dx9s.vert`.
    pub vs_constants: [[f32; 4]; super::vs::MAX_VS_UNIFORMS as usize],
}

/// What a pass's vertex stage needs besides its keys.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VertexInputs {
    /// The mesh's UV sets.
    pub uv_sets: u32,
    /// The mesh carries normals.
    pub has_normal: bool,
    /// The mesh carries the authored tangent frame (`MeshDesc::tangent_offset`
    /// and `bitangent_offset`).
    pub has_frame: bool,
    /// The directional lights in the rig (`<= 2`).
    pub directional: u32,
    /// Texture transform `k`'s first two rows per stage.
    pub tex_trans: [[[f32; 4]; 2]; 8],
}

impl VertexUniform {
    /// The block for `keys` (the pass's stage keys) and `request` (its
    /// lighting request) with a program reading `colours`.
    ///
    /// # Errors
    ///
    /// A key or lighting refusal, as a [`VertexRefusal`].
    pub fn new(
        keys: &[u32],
        request: u32,
        colours: u16,
        inputs: &VertexInputs,
    ) -> Result<Self, VertexRefusal> {
        let packed = stage_keys(keys, inputs.uv_sets, inputs.has_frame)?;
        // A colour a stage writes (after the lighting) needs
        // nothing from the request.
        let request = lighting(request, colours & !stage_colours(keys))?;
        let mut tex_trans = [[0.0; 4]; 16];
        for (rows, chunk) in inputs
            .tex_trans
            .iter()
            .zip(tex_trans.as_chunks_mut::<2>().0.iter_mut())
        {
            chunk.copy_from_slice(rows);
        }
        Ok(Self {
            keys: packed,
            config: [
                u32::try_from(keys.len()).unwrap_or(u32::MAX),
                inputs.uv_sets,
                request,
                inputs.directional.min(MAX_DIRECTIONAL)
                    | if inputs.has_normal {
                        CONFIG_HAS_NORMAL
                    } else {
                        0
                    }
                    | if inputs.has_frame {
                        CONFIG_HAS_FRAME
                    } else {
                        0
                    },
            ],
            tex_trans,
            vs_constants: [[0.0; 4]; super::vs::MAX_VS_UNIFORMS as usize],
        })
    }

    /// The block an authored vertex program reads: no stage keys, the
    /// pass's texture transform rows, and its uniform slots.
    #[must_use]
    pub fn authored(
        inputs: &VertexInputs,
        vs_constants: [[f32; 4]; super::vs::MAX_VS_UNIFORMS as usize],
    ) -> Self {
        let mut tex_trans = [[0.0; 4]; 16];
        for (rows, chunk) in inputs
            .tex_trans
            .iter()
            .zip(tex_trans.as_chunks_mut::<2>().0.iter_mut())
        {
            chunk.copy_from_slice(rows);
        }
        Self {
            keys: [[0; 4]; 2],
            config: [0, inputs.uv_sets, 0, 0],
            tex_trans,
            vs_constants,
        }
    }
}

/// Why a pass's vertex stage cannot be drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum VertexRefusal {
    /// A stage key.
    #[error(transparent)]
    Key(#[from] KeyRefusal),
    /// The lighting request.
    #[error(transparent)]
    Lighting(#[from] LightingRefusal),
}

#[cfg(test)]
mod tests;
