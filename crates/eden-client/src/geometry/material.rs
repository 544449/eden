//! Which texture a geoset samples, and the blend state it draws with.

use eden_assets::composite::{TexBlitId, blit_slot_for, is_composited};
use eden_assets::map::FileId;
use eden_assets::material::amat::Grmt;
use eden_assets::material::layered::LayeredLayer;
use eden_assets::material::types::{CombineOp, TextureIndex};
use eden_assets::material::{MaterialSection, TexFlags};
use eden_assets::model::{MaterialIndex, TextureTable};

use super::model::BinaryAmat;

/// **The atlas mapping.** Which composite slot a geoset's material samples, or
/// `None` when it samples the model's own textures.
///
/// The client samples the atlas of `slot = combine byte & 0x1F` when `slot <= 5` and
/// that slot is filled. `eden-assets` parses the byte as `CombineOp`, and
/// [`blit_slot_for`] is the whole of the join — **including the `+1` bias**, which is
/// the trap: `COMBINE_TABLE` is `[6, 0, 1, 2, 3, 4, 5]`, so disk `0` means *no blit
/// texture* and disk `1` means slot `0`. Forget it and every layer shifts one slot,
/// skin layers draw armour, and the picture still looks like a character.
///
/// **Per material LAYER, never per sub-model.** Binding one atlas for the whole
/// character puts the face's skin rect on the top-left quarter of the chest
/// armour rect, squashed 2:1, with correct geometry, shading and placement —
/// and nothing in a picture shows it.
///
/// Takes the **first layer that names a composited slot**. A material's layers
/// are a multi-texture stack and this path binds one image, so the choice is
/// stated rather than implied: the base albedo is the layer whose selector
/// reaches a composite destination, and the later ones are detail passes this
/// path does not draw. [`is_composited`] is what excludes slots 3-5, which are
/// expressible on disk and which the client always falls through to the model's
/// own textures for.
///
/// Both dialects, through [`texture_layers`]: a binary layer takes the same
/// `& 0x1F` slot test.
///
/// The same reading as `eden-render`'s helper of the same name, deliberately:
/// that one is a test harness reading the archive directly and this one is the
/// production path, so the two exercise it through different doors.
pub(super) fn layer_slot(materials: &MaterialSection, index: MaterialIndex) -> Option<TexBlitId> {
    texture_layers(materials, index)
        .filter_map(|(_, combine)| blit_slot_for(combine))
        .find(|slot| is_composited(*slot))
}

/// A geoset's material's layers as `(texture index, combine op)`, from
/// whichever dialect its index lands in — the two fields both dialects carry
/// and both texture walks read.
///
/// **The index is into one combined array**: layered materials at `[0, L)`,
/// binary at `[L, L + B)`. A binary material's layers are its record-byte-6 run
/// (`BinaryMaterials::layers_of`). Empty for an index past both arrays.
fn texture_layers(
    materials: &MaterialSection,
    index: MaterialIndex,
) -> impl Iterator<Item = (TextureIndex, CombineOp)> + '_ {
    let i = usize::from(index.0);
    let layered = materials
        .layered
        .materials
        .get(i)
        .map_or_default(|m| materials.layered.layers_of(m));
    let binary = i
        .checked_sub(materials.layered.materials.len())
        .and_then(|j| materials.binary.materials.get(j))
        .map_or_default(|m| materials.binary.layers_of(m));
    layered
        .iter()
        .map(|l| (l.texture, l.combine))
        .chain(binary.iter().map(|l| (l.texture, l.combine)))
}

/// **The base-texture mapping.** The `.dat` file id of the texture a geoset's
/// material samples at **layer 0**, or `None`.
///
/// The other half of [`layer_slot`]'s read: `idx = texture byte & 0x7F`, and
/// when no blit texture is bound the draw takes the base texture at `idx` —
/// parallel to the model's `0x0FA5` table, whose entry count bounds
/// `idx`. So the chain is `Geoset::material` -> layer -> `TextureIndex.index`
/// -> [`TextureTable::file_id`], and `eden-assets` has already applied the `&
/// 0x7F` and the range test.
///
/// # Layer 0 only, and it is a decision rather than a shortcut
///
/// A material is a multi-texture stack; a [`MeshDesc`](eden_assets::model::MeshDesc) carries
/// **one** texture. On a multi-layer material, what is lost is the later layers' **detail
/// overlay**: a missing detail, not wrong texels, which is the safe direction of error.
/// Multi-layer blending is not done here.
///
/// It takes layer 0 unconditionally rather than *"the first layer that names a
/// texture"*, which is the difference from [`layer_slot`]: skipping a layer
/// whose entry is empty would silently promote a detail overlay to the base
/// image, and an overlay drawn as a base image IS wrong texels.
///
/// # What each `None` is
///
/// A material index past both dialects' arrays; a material owning no layers;
/// an index at or past the table's count, which the client draws white; an
/// **empty** entry, which retail files hold by design; and an entry that is not
/// id-encoded. None of them is an error and all of them draw untextured.
pub(super) fn base_texture_of(
    materials: &MaterialSection,
    textures: &TextureTable<'_>,
    index: MaterialIndex,
) -> Option<u32> {
    let (texture, _) = texture_layers(materials, index).next()?;
    textures.file_id(texture.index).map(FileId::get)
}

/// The `.dat` file id of the model's **dye mask**: where a held item's dye
/// takes, in the texture the armour slot recolours.
///
/// A blit slot's texture comes from the first layer that names the slot
/// (layered materials, then binary ones). That layer's combine byte with `0x20`
/// ([`CombineOp::high_bit`]) says that the table's **next** entry is the slot's
/// mask; a later layer's bit is not read.
pub(super) fn dye_mask(materials: &MaterialSection, textures: &TextureTable<'_>) -> Option<u32> {
    let count = materials
        .layered
        .materials
        .len()
        .saturating_add(materials.binary.materials.len());
    let (texture, combine) = (0..count)
        .filter_map(|i| u16::try_from(i).ok())
        .flat_map(|i| texture_layers(materials, MaterialIndex(i)))
        .find(|(texture, combine)| {
            blit_slot_for(*combine) == Some(TexBlitId::Armour)
                && usize::from(texture.index) < textures.len()
        })?;
    combine
        .high_bit
        .then(|| textures.file_id(texture.index.checked_add(1)?))
        .flatten()
        .map(FileId::get)
}

/// What a geoset's material contributes to its draw: the first texture op,
/// whether layer 0 asks for the sharp-cutout reference, the render-queue band
/// and the depth-write rule (`layered_draw_order`).
///
/// A **layered** material reads its own layer run, layer 0 first -- the
/// selector `each_geoset_takes_its_blend_inputs_from_material_layer_0` pins.
///
/// A **binary** material's op is its `.amat` file's first
/// (`binary_amats`, indexed past the layered count as the combined index is);
/// its band and depth rule are `binary_draw_order`. Its `sharp_cutout` stays
/// `false`: it comes from `GRSN` through a bit remap that is not implemented.
///
/// `(None, false)` when there is no material op to read — which draws opaque,
/// and is what Eden did before any of this existed.
pub(super) fn blend_inputs(
    materials: Option<&MaterialSection>,
    binary_amats: &[BinaryAmat],
    index: MaterialIndex,
) -> BlendInputs {
    let Some(section) = materials else {
        return BlendInputs::OPAQUE;
    };
    if let Some(material) = section.layered.materials.get(usize::from(index.0))
        && let Some(layer) = section.layered.layers_of(material).first()
    {
        // A fixed pixel-program material (`crate::layered_ps`) takes its
        // technique's `GRMT` band and depth rule and its pass-0 cull, as a
        // binary material's; its blend is the `DX9S` pass's.
        let ops: Vec<u32> = section
            .layered
            .layers_of(material)
            .iter()
            .map(|l| l.raw_op.get())
            .collect();
        if let Some(built) = crate::layered_ps::technique_for(material, &ops, false) {
            let (band, depth_write) = binary_draw_order(built.grmt, material.flags.word0);
            return BlendInputs {
                op: None,
                sharp_cutout: false,
                band,
                depth_write_off: !depth_write,
                cull: crate::cull_mode::binary(material.flags.word0, built.cull),
            };
        }
        let (band, depth_write) = layered_draw_order(material, section.layered.layers_of(material));
        return BlendInputs {
            op: Some(layer.raw_op.get()),
            sharp_cutout: layer.tex_flags.contains(TexFlags::SHARP_CUTOUT),
            band,
            depth_write_off: !depth_write,
            cull: crate::cull_mode::layered(material.flags.word0),
        };
    }
    let Some(j) = usize::from(index.0).checked_sub(section.layered.materials.len()) else {
        return BlendInputs::OPAQUE;
    };
    let amat = binary_amats.get(j).cloned().unwrap_or_default();
    let flags = section
        .binary
        .materials
        .get(j)
        .map_or(0, |material| material.flags.word0);
    let (band, depth_write) = binary_draw_order(amat.grmt, flags);
    BlendInputs {
        op: amat.op,
        sharp_cutout: false,
        band,
        depth_write_off: !depth_write,
        cull: crate::cull_mode::binary(flags, amat.dx9s_cull),
    }
}

/// The ZWRITE at pass 0 over shader flags `sf` and material flags `mf`; the device-mode and
/// shader-pass terms are zero for a world prop.
fn game_depth_write(sf: u32, mf: u32) -> bool {
    sf & 0x0380_0000 == 0
        && (sf & 0x0400_0000 == 0 || (sf & 0x0040_0000 != 0 && mf & 0x000E_0000 == 0))
        && sf & 0x100 == 0
}

/// A binary material's `(band, depth_write)`.
///
/// `GRMT`'s band replaces the default 2, and the shader flags are
/// `GRMT bits | (mf>>3 & 0x10) | (mf&1)<<1 | (mf&0x60)<<2 | (mf>>2 &
/// 0x1000)` (so `mf 0x40` -> `sf 0x100`, no depth write); a refused `GRMT`
/// keeps band 2 and adds nothing. `mf` is record `word0`; Assumed: the caller's
/// extra key flags are 0.
pub(super) fn binary_draw_order(grmt: Option<Grmt>, mf: u32) -> (u8, bool) {
    let Some(grmt) = grmt.filter(Grmt::accepted) else {
        return (2, game_depth_write(0, mf));
    };
    let sf = grmt.shader_flags()
        | (mf >> 3 & 0x10)
        | (mf & 1) << 1
        | (mf & 0x60) << 2
        | (mf >> 2 & 0x1000);
    (grmt.sort_band(), game_depth_write(sf, mf))
}

/// A layered material's render-queue band and whether it writes depth at
/// pass 0: `(band, depth_write)`.
///
/// The band is the sort band over record byte 1 through `SORT_TABLE`; the depth
/// rule is [`game_depth_write`] at pass 0. The material's flags add
/// `(materialFlags & 0x78) << 2`, so `mf 0x40` sets `sf 0x100`, no depth write
/// (model 0x287A9):
///
/// ```text
/// transparent = ops[0] not in {0,1,2} && ops[last] not in {1,2}
///               && any layer lacks GR_TEXFLAG 0x40000
/// mixed = transparent && (ops[0] not in {3,13} || a later op differs)
/// ```
pub(super) fn layered_draw_order(
    material: &eden_assets::material::layered::LayeredMaterial,
    layers: &[LayeredLayer],
) -> (u8, bool) {
    let ops: Vec<u32> = layers.iter().map(|layer| layer.raw_op.get()).collect();
    let (Some(&first), Some(&last)) = (ops.first(), ops.last()) else {
        return (2, true);
    };
    let transparent = !matches!(first, 0..=2)
        && !matches!(last, 1 | 2)
        && layers
            .iter()
            .any(|layer| layer.tex_flags.bits() & 0x0004_0000 == 0);
    let mixed =
        transparent && (!matches!(first, 3 | 13) || ops.iter().skip(1).any(|&op| op != first));
    let mf = material.flags.word0;
    let sf = if transparent { 0x0400_0000 } else { 0 }
        | if mixed { 0x0040_0000 } else { 0 }
        | (mf & 0x78) << 2;
    let depth_write = game_depth_write(sf, mf);
    // Sort band 0 resolves by the transparent bit; an authored band outside the
    // shader's family is clamped. 12/13/14 are unreachable for a model
    // material.
    let authored = material
        .sort_band
        .map_or(0, eden_assets::material::SortBand::get);
    let band = if authored == 0 {
        if transparent { 11 } else { 2 }
    } else if transparent {
        if matches!(authored, 1..=3) {
            11
        } else {
            authored
        }
    } else if matches!(authored, 1..=3 | 12..=14) {
        authored
    } else {
        2
    };
    (band, depth_write)
}

/// What a geoset's material says about blending, before any of it is resolved
/// into render state.
///
/// **Layer 0 is exact only for a single-pass material.** A multi-pass
/// material's framebuffer op is that of the layer that starts its last pass,
/// not `ops[0]`. Eden draws one pass per part and cannot express multi-pass, so
/// this is the first pass's equation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct BlendInputs {
    /// The material's first texture op: layer 0's array-4 value after
    /// `ARRAY4_TABLE`.
    ///
    /// **`Some(0)` and `None` are different and both draw opaque.** `Some(0)`
    /// is the client's own sentinel, which disables blending; `None` means
    /// Eden read no op at all, because the geoset's material is in the binary
    /// dialect or the section did not parse. Keeping them apart here is what
    /// lets a later reader tell "the client says opaque" from "we did not
    /// look".
    pub(crate) op: Option<u32>,
    /// Whether layer 0 carries texture flag bit 18, the `ALPHAREF 0xC0`
    /// selector.
    pub(crate) sharp_cutout: bool,
    /// The material's render-queue band, `1..=16`, or `0` when nothing was
    /// resolved (drawn as band 2, the opaque default). See
    /// `layered_draw_order` and `binary_draw_order`.
    pub(crate) band: u8,
    /// Whether the material's shader turns depth WRITES off (the client's rule).
    /// Negative so the `Default` -- and every part with no
    /// material -- keeps writing depth, as everything did before the rule.
    pub(crate) depth_write_off: bool,
    /// The face-cull mode, `crate::cull_mode`. `Cull::None` (the default) for
    /// a part with no material, as everything drew before the rule.
    pub(crate) cull: eden_assets::material::Cull,
}

impl BlendInputs {
    /// No op read, no sharp cutout, band unresolved, depth written: the state
    /// a part draws opaque in.
    pub(crate) const OPAQUE: Self = Self {
        op: None,
        sharp_cutout: false,
        band: 0,
        depth_write_off: false,
        cull: eden_assets::material::Cull::None,
    };
}
