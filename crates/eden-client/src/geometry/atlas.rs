//! Building the composite atlases a character's parts sample.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use eden_assets::composite::{
    Atlas, BodyColours, CompositeData, CompositeRes, Image, ResolvedModel, execute, plan_model,
};
use eden_assets::texture::{
    AtexImage, DEFAULT_DIMENSION_CAP, TextureFormat, expand_into, rgba8_len,
};
use eden_store::AssetSource;

use super::CharacterAtlas;
use super::runtime_form::fetch;
use crate::agent_model::load_phases::{LoadPhases, SourcePhases};

/// The resolution the composite atlases are built at.
///
/// `Full`, matching the client's own quality-2 path. `Half` exists in the
/// format and halves both atlas dimensions; nothing here chooses between them
/// per run, so the constant states which one is meant rather than leaving a
/// literal at the call site.
const COMPOSITE_RES: CompositeRes = CompositeRes::Full;

/// Builds this appearance's composite atlases: the CPU blit pipeline, run.
///
/// One [`Atlas`] per destination slot any part's plan writes into, executed in
/// plan order — `plan_component` yields the client's own blit order, and a
/// later blit overwriting an earlier one *is* the compositor's layering.
///
/// **Nothing here is fatal.** A source image that will not fetch or will not
/// decode is counted and skipped; the atlas keeps the texels it did get, and
/// the parts that sample it draw with a hole rather than not at all. That is
/// this module's failure policy applied to texels instead of to vertices, and
/// it is why the return type is a `Vec` and not a `Result`.
///
/// **A hole is not invisible, and that is what `atlas_fill` is for.** The
/// sentence above says a part "draws with a hole"; a hole draws **opaque
/// black** — `Atlas::new` starts transparent and `mesh.frag` discards alpha and
/// writes `1.0` — so an atlas nobody filled produces a silhouette a reader
/// reads as missing geometry rather than as a missing texture.
/// [`eden_assets::composite::Coverage`] was already computed on every blit and
/// dropped; the summary event now carries it per slot, so an atlas with a
/// written count near zero is legible from the log alone.
///
/// **Dyed.** Each worn piece composites with the
/// `(color, material)` pair its `pieces[]` slot carried, which
/// [`CharacterCard::dye`](crate::pregame::CharacterCard::dye) brings this far
/// and [`appearance_of`](super::appearance_of) joins onto the item id. The dye
/// and the blit order are [`plan_model`]'s contract, not decisions made here.
///
/// With the character's skin and hair colours (`body`,
/// `super::body_colours`): the base components' skin and
/// hair colour set (`plan_model`);
/// [`BodyColours::default`] composites them uncoloured.
pub(crate) fn build_atlases_coloured(
    source: &dyn AssetSource,
    data: &CompositeData,
    model: &ResolvedModel,
    body: BodyColours,
) -> Vec<CharacterAtlas> {
    let mut images = |file_id: u32, phases: &mut LoadPhases| {
        let mut split = SourcePhases::default();
        let image = load_rgba_timed(source, file_id, &mut split);
        phases.add_source(split);
        image.map(Arc::new)
    };
    build_atlases_with(&mut images, data, model, body, &mut LoadPhases::default())
}

/// A source image by file id, decoded or served from a cache, its cost added
/// to the [`LoadPhases`] (`agent_model::load_cache`).
pub(crate) type SourceImages<'a> = dyn FnMut(u32, &mut LoadPhases) -> Option<Arc<SourceImage>> + 'a;

/// [`build_atlases_coloured`] with the source images from `images`, and the
/// blit and source costs added to `phases`.
pub(crate) fn build_atlases_with(
    images: &mut SourceImages<'_>,
    data: &CompositeData,
    model: &ResolvedModel,
    body: BodyColours,
    phases: &mut LoadPhases,
) -> Vec<CharacterAtlas> {
    // `BTreeMap` and not a `HashMap`: the slot order is the output order, and
    // a run that logs its atlases should print them in the same order twice.
    let mut atlases: BTreeMap<usize, Option<Atlas>> = BTreeMap::new();
    let mut blits = 0usize;
    let mut missing = 0usize;
    // `(written, clipped)` per destination slot, summed over that slot's blits.
    let mut coverage: BTreeMap<usize, (u64, u64)> = BTreeMap::new();

    // **`parts` AND `blit_only`, and the second half is the whole of the black
    // skin fix.** Geometry and texture are two independent outputs of one
    // component: a base part a worn item replaces loses its GEOMETRY and keeps
    // its TEXTURE BLIT.
    //
    // `load_character`'s fetch loop reads `parts` alone, which is correct and is
    // why suppression still works; this loop must read both, or the skin atlas
    // for every character wearing replacing armour is left empty and every body
    // geoset sampling slot 0 draws OPAQUE BLACK -- `Atlas::new` starts
    // transparent and `mesh.frag` discards alpha.
    //
    // The same shape the `geometry == 0` case has always had here: that loop
    // filters on geometry, this one does not look at it.
    //
    // **Order and colour are `plan_model`'s** (eden-assets): component by
    // component, the base part before the worn item. Walking `parts` then `blit_only`
    // here blitted every replaced base part LAST, over the worn piece's rects -- the
    // beige legs.
    for blit in &plan_model(data, model, COMPOSITE_RES, body) {
        // `Atlas::new` is `None` for exactly slots 3, 4 and 5, which the
        // compositor never writes. A plan naming one is a decode finding
        // rather than a fetch failure, so it is not counted as one -- and
        // the `None` is cached so it is not re-attempted per blit.
        let Some(atlas) = atlases
            .entry(blit.slot.index())
            .or_insert_with(|| Atlas::new(blit.slot, COMPOSITE_RES))
            .as_mut()
        else {
            continue;
        };
        phases.sources = phases.sources.saturating_add(1);
        let Some(colour) = images(blit.colour_file_id, phases) else {
            missing = missing.saturating_add(1);
            continue;
        };
        let mask = blit.mask_file_id.and_then(|id| {
            phases.sources = phases.sources.saturating_add(1);
            images(id, phases)
        });
        let landed = LoadPhases::time(&mut phases.blit, || {
            execute(
                atlas,
                blit,
                colour.as_image(),
                mask.as_deref().map(SourceImage::as_image),
            )
        });
        if let Ok(landed) = landed {
            blits = blits.saturating_add(1);
            // **The compositor's own integrity signal, joined to a
            // consumer.** [`Coverage`] was computed on every blit and
            // dropped here, which made an atlas nobody filled
            // indistinguishable from one everybody did — and a part
            // sampling an unwritten region of a bound atlas draws OPAQUE
            // BLACK, because `Atlas::new` starts transparent and
            // `mesh.frag` discards alpha and writes 1.0. Summed per slot
            // and reported below; see [`atlas_fill`] for what the two
            // numbers mean and for why `written` may exceed the atlas.
            let into = coverage.entry(blit.slot.index()).or_default();
            into.0 = into.0.saturating_add(landed.written);
            into.1 = into.1.saturating_add(landed.clipped);
        }
    }

    // **A slot nothing landed in is NOT bound, because the client's own test is
    // whether the slot holds a texture rather than whether a plan named one.**
    // The client's model holds a texture handle or a null, and a compositor that
    // produced nothing leaves the null -- at which point the client samples the
    // model's own texture. Eden has a third state the client does not: the `Atlas`
    // is created from the PLAN, above, before any source image is fetched, so a
    // plan whose every source then refuses leaves a fully transparent atlas here.
    // Emitting it bound the caller to it, and `mesh.frag` discards alpha and writes
    // 1.0 -- so the part drew OPAQUE BLACK exactly where the client draws the
    // model's own texture.
    //
    // **Zero, not a threshold.** A partially written atlas still binds: the
    // client has one texture with unwritten regions in that case too, and there
    // is no threshold it corroborates. Only "nothing landed" is the null.
    //
    // The dropped slots stay in the summary below, because an atlas that
    // vanished is exactly the thing a reader needs to see.
    let dropped: Vec<usize> = atlases
        .iter()
        .filter(|(slot, atlas)| atlas.is_some() && written_into(**slot, &coverage) == 0)
        .map(|(slot, _)| *slot)
        .collect();
    let out: Vec<CharacterAtlas> = atlases
        .into_iter()
        .filter(|(slot, _)| written_into(*slot, &coverage) > 0)
        .filter_map(|(slot, atlas)| {
            atlas.map(|atlas| CharacterAtlas {
                slot,
                width: atlas.width(),
                height: atlas.height(),
                pixels: atlas.pixels().to_vec(),
            })
        })
        .collect();
    let fill: Vec<(usize, u64, u64, u64)> = out
        .iter()
        .map(|atlas| atlas_fill(atlas, &coverage))
        .collect();
    tracing::info!(
        atlases = out.len(),
        blits,
        missing_sources = missing,
        // Slots a plan named and no blit reached, so nothing is bound for them
        // and the parts sampling them take their own base texture. A non-empty
        // list beside a non-zero `missing_sources` is a source image that would
        // not fetch or decode; a non-empty list beside `missing_sources = 0`
        // means the blits ran and landed nothing, which is a compositor finding
        // rather than an asset one.
        unfilled_slots = ?dropped,
        // `(slot, texels written, texels clipped, texels in the atlas)`, one
        // tuple per atlas. **A slot whose written count is a small fraction of
        // its size is the shape of a black character**: every part whose
        // material names that slot samples texels no blit reached. It is
        // reported rather than asserted because there is no threshold the
        // client corroborates — the client never clears a blit texture and so
        // has no behaviour for an unwritten texel at all.
        atlas_fill = ?fill,
        "character atlases composited"
    );
    out
}

/// How many texels landed in one slot, summed over every blit that targeted it.
///
/// `0` is the client's null blit texture — see [`build_atlases_coloured`], which refuses
/// to emit such a slot so the caller falls through to the base texture. Shared
/// with [`atlas_fill`] so the number the summary prints and the number the
/// decision is taken on cannot drift apart; two readings of one quantity is how
/// the summary comes to say an atlas was bound that was not.
fn written_into(slot: usize, coverage: &BTreeMap<usize, (u64, u64)>) -> u64 {
    coverage.get(&slot).map_or(0, |(written, _)| *written)
}

/// One atlas's `(slot, written, clipped, texels)` row for the summary event.
///
/// `written` is the sum of [`eden_assets::composite::Coverage::written`] over
/// every blit that targeted the slot, so **it may exceed the atlas's texel
/// count**: the compositor's layering is a later blit overwriting an earlier
/// one, and both are counted. It is therefore an upper bound on how much of the
/// atlas is filled, which is the safe direction — a *low* number is the finding
/// and cannot be manufactured by double-counting.
///
/// `clipped` is [`eden_assets::composite::Coverage::clipped`]: texels a step
/// named that fell outside the source image or outside the atlas. Non-zero on
/// retail data means a source image is not the size its bounding box says.
pub(super) fn atlas_fill(
    atlas: &CharacterAtlas,
    coverage: &BTreeMap<usize, (u64, u64)>,
) -> (usize, u64, u64, u64) {
    let (written, clipped) = coverage.get(&atlas.slot).copied().unwrap_or_default();
    let texels = u64::from(atlas.width).saturating_mul(u64::from(atlas.height));
    (atlas.slot, written, clipped, texels)
}

/// The guild cape's atlas, blit slot 2: `tabard` rendered as
/// the composite's emblem renderer renders it
/// (`eden_assets::composite::emblem`); `None` when its background will not
/// load.
///
/// Its alpha is the composite's own, as the client's blit texture holds it:
/// the cape's `DX9S` pass (`ps_1_1`, 7 tokens: `a = sat(2·t0.a)·c0.a`,
/// `rgb = t1·sat(2·t0.a − 1) + t0·v0`; `SRCALPHA` blend, `GEQUAL 1`) reads it
/// raw, so a background texel (packed alpha up to 127) draws opaque and adds no
/// sheen.
pub(crate) fn emblem_atlas(
    source: &dyn AssetSource,
    tabard: &eden_assets::composite::emblem::GuildTabard,
) -> Option<CharacterAtlas> {
    let emblems = crate::tabard::emblem_file_ids();
    let image = eden_assets::composite::emblem::render_emblem(tabard, emblems, |file_id| {
        load_rgba(source, file_id).map(|image| eden_assets::composite::emblem::EmblemImage {
            width: image.width,
            height: image.height,
            pixels: image.pixels,
        })
    })?;
    Some(CharacterAtlas {
        slot: eden_assets::composite::TexBlitId::Emblem.index(),
        width: image.width,
        height: image.height,
        pixels: image.pixels,
    })
}

/// One decoded source image, owned for the length of a blit.
///
/// `pub(crate)` because [`crate::scene::geometry`] decodes a scene model's own
/// base textures through the same [`load_rgba`]: a `.dat` record walked as
/// ATEX and expanded to `R8G8B8A8` is one operation, and giving the scene its
/// own copy of it would give it its own dimension cap and its own idea of what
/// a decode failure means.
pub(crate) struct SourceImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<u8>,
    /// The ATEX was `DXTN`: its ramp (the client GPU's `.a`, a normal map's
    /// X) was decoded into red, alpha 255 (`eden_assets::texture::rgba`).
    pub(crate) dxtn: bool,
}

impl SourceImage {
    fn as_image(&self) -> Image<'_> {
        Image {
            width: self.width,
            height: self.height,
            pixels: &self.pixels,
        }
    }
}

/// Fetches one `.dat` record, walks it as ATEX, decodes level 0 and expands it
/// to straight `R8G8B8A8`.
///
/// `None` for every failure, deliberately: the caller counts them and the atlas
/// keeps whatever else composited. A source image is one piece of one
/// character's skin, and refusing the character over it would be the
/// placeholder failure in a different costume.
///
/// The same is true of a scene model's base texture, which is why
/// [`crate::scene::geometry`] calls this rather than repeating it: an id that
/// resolves to something that is not an ATEX leaves that part untextured.
pub(crate) fn load_rgba(source: &dyn AssetSource, file_id: u32) -> Option<SourceImage> {
    load_rgba_timed(source, file_id, &mut SourcePhases::default())
}

/// [`load_rgba`], its fetch, decode and expansion times added to `phases`.
pub(crate) fn load_rgba_timed(
    source: &dyn AssetSource,
    file_id: u32,
    phases: &mut SourcePhases,
) -> Option<SourceImage> {
    let bytes = LoadPhases::time(&mut phases.fetch, || fetch(source, file_id)).ok()?;
    rgba_from_bytes(&bytes, phases)
}

/// [`load_rgba_timed`] after the fetch.
fn rgba_from_bytes(bytes: &[u8], phases: &mut SourcePhases) -> Option<SourceImage> {
    let began = Instant::now();
    // A `DX9S` material's sampler may name a `DDS ` file.
    if let Some((width, height, pixels)) = eden_assets::material::dx9s::dds::decode_level0(bytes) {
        phases.decode = phases.decode.saturating_add(began.elapsed());
        return Some(SourceImage {
            width,
            height,
            pixels,
            dxtn: false,
        });
    }
    let image = AtexImage::parse(bytes, DEFAULT_DIMENSION_CAP).ok()?;
    let desc = image.desc();
    let (width, height) = desc.level_dimensions(0);

    let mut blocks = vec![0u8; usize::try_from(desc.level_bytes(0)).ok()?];
    image.decode_level_into(0, &mut blocks).ok()?;
    phases.decode = phases.decode.saturating_add(began.elapsed());

    let mut pixels = vec![0u8; rgba8_len(width, height)?];
    LoadPhases::time(&mut phases.expand, || {
        expand_into(desc.format, width, height, &blocks, &mut pixels)
    })
    .ok()?;
    Some(SourceImage {
        width,
        height,
        pixels,
        dxtn: desc.format == eden_assets::texture::TextureFormat::Dxtn,
    })
}

/// A scene texture as it reaches the GPU: its own `DXTn` levels when the
/// client uploads that format as a D3D9 `DXTn`, else expanded `R8G8B8A8`.
pub(crate) enum SceneImage {
    /// Expanded on the CPU: uncompressed `DDS `, and `DXTL`, whose fold a
    /// block upload cannot reproduce — see [`block_kind`].
    Rgba(SourceImage),
    /// Every level the file carries, level 0 first.
    Blocks {
        width: u32,
        height: u32,
        kind: crate::scene::geometry::TextureBlocks,
        /// The format whose [`expand_into`] gives `levels[0]` as the GPU
        /// samples the blocks ([`block_kind`]).
        expand_as: TextureFormat,
        levels: Vec<Vec<u8>>,
        dxtn: bool,
    },
}

/// The block upload for an ATEX format, as the client's: the D3D9 format the
/// client creates, with the blocks copied unchanged; and the format whose CPU
/// [`expand_into`] samples like the GPU (the RGBA8 fallback, and every CPU
/// reader of the texels):
///
/// * `DXT1`→`DXT1`, `DXT3`→`DXT3`, `DXT5`→`DXT5`.
/// * `DXT2`→`D3DFMT_DXT2` (`BC2`), `DXT4`→`D3DFMT_DXT4` (`BC3`), sampled as
///   stored: nobody un-premultiplies (the client un-premultiplies only on its
///   CPU fallback). Expanded as `DXT3` / `DXT5`, the same decode without the
///   divide.
/// * `DXTN`→`DXT5` raw: the GPU returns `(0x80, G, B, X)` and the programs
///   read X from `.w`. Expanded as `DXT5`, not with the CPU blitter's
///   "ramp into red", so the fallback gives the channels the shaders read.
/// * `DXTA`→`DXT5` re-blocked (the client's DXTA-to-DXT5 blitter).
///
/// `None` keeps the RGBA path: `DXTL` (created as `DXT5`, `L` in alpha, and
/// the client's consumers multiply; Eden folds `rgb * L` on the CPU, ≤ 1 LSB
/// from them — a view cannot multiply).
const fn block_kind(
    format: TextureFormat,
) -> Option<(crate::scene::geometry::TextureBlocks, TextureFormat)> {
    use crate::scene::geometry::TextureBlocks;
    match format {
        TextureFormat::Dxt1 => Some((TextureBlocks::Bc1, TextureFormat::Dxt1)),
        TextureFormat::Dxt2 | TextureFormat::Dxt3 => {
            Some((TextureBlocks::Bc2, TextureFormat::Dxt3))
        }
        TextureFormat::Dxt4 | TextureFormat::Dxt5 | TextureFormat::Dxta | TextureFormat::Dxtn => {
            Some((TextureBlocks::Bc3, TextureFormat::Dxt5))
        }
        TextureFormat::Dxtl => None,
    }
}

/// The colour half the client appends to each `DXTA` block to make it `DXT5`
/// (the DXTA-to-DXT5 blitter): `c0 = 0xFFFF`,
/// `c1 = 0xFFFE`, every index 0 — white, as the client's DXTA blitter decodes it.
const DXTA_COLOUR_HALF: [u8; 8] = [0xFF, 0xFF, 0xFE, 0xFF, 0, 0, 0, 0];

/// A `DDS ` file whose `fourCC` is a block format [`block_kind`] uploads:
/// its levels sliced out as stored (the client hands D3D9 the raw level
/// bytes). `None` for any other file, which then takes the
/// RGBA path (uncompressed `DDS`, `AL8`, and the rest).
fn dds_blocks(bytes: &[u8]) -> Option<SceneImage> {
    use eden_assets::texture::dds::{DdsFormat, DdsImage};
    let image = DdsImage::parse(bytes).ok()?;
    let DdsFormat::Block(format) = image.format else {
        return None;
    };
    let (kind, expand_as) = block_kind(format)?;
    if format == TextureFormat::Dxta {
        // Stored 8-byte blocks would need the re-block; none is known to
        // ship as `DDS`, so it keeps the RGBA path.
        return None;
    }
    let block = usize::try_from(format.block_bytes()).ok()?;
    let mut at = image
        .level0
        .as_ptr()
        .addr()
        .checked_sub(bytes.as_ptr().addr())?;
    let mut levels = Vec::new();
    for level in 0..image.levels {
        let side = |v: u32| usize::try_from(v.checked_shr(level).unwrap_or(0).max(1).div_ceil(4));
        let len = side(image.width)
            .ok()?
            .checked_mul(side(image.height).ok()?)?
            .checked_mul(block)?;
        levels.push(bytes.get(at..at.checked_add(len)?)?.to_vec());
        at = at.checked_add(len)?;
    }
    Some(SceneImage::Blocks {
        width: image.width,
        height: image.height,
        kind,
        expand_as,
        levels,
        // As the RGBA path flags a `DDS ` (`rgba_from_bytes`).
        dxtn: false,
    })
}

/// Fetches one `.dat` record and decodes it as [`SceneImage`]: for a
/// block-uploaded format every level is decoded (sub-codes undone) and none is
/// expanded. `None` for every failure, as [`load_rgba`]. A level past 0 that
/// will not decode ends the chain there.
pub(crate) fn load_scene_image(source: &dyn AssetSource, file_id: u32) -> Option<SceneImage> {
    let bytes = fetch(source, file_id).ok()?;
    // An enabled texture pack's replacement takes the RGBA path, whose mips
    // the renderer makes (`texmod_hook`).
    // A `DXTN` original's replacement stays the device's texel, flagged as
    // the block path flags it; `DXTL` folds as the RGBA path does.
    if let Some((mut image, format)) = crate::texmod_hook::swap_device(&bytes) {
        if format == Some(TextureFormat::Dxtl) {
            crate::texmod_hook::as_expanded(TextureFormat::Dxtl, &mut image);
        }
        let (width, height) = (image.width, image.height);
        if let Some(pixels) = crate::texmod_hook::level0_at(image, width, height) {
            return Some(SceneImage::Rgba(SourceImage {
                width,
                height,
                pixels,
                dxtn: format == Some(TextureFormat::Dxtn),
            }));
        }
    }
    if let Some(image) = dds_blocks(&bytes) {
        return Some(image);
    }
    let format = AtexImage::parse(&bytes, DEFAULT_DIMENSION_CAP)
        .ok()
        .map(|image| image.desc().format);
    let Some((kind, expand_as)) = format.and_then(block_kind) else {
        return rgba_from_bytes(&bytes, &mut SourcePhases::default()).map(SceneImage::Rgba);
    };
    let image = AtexImage::parse(&bytes, DEFAULT_DIMENSION_CAP).ok()?;
    let desc = image.desc();
    let mut levels = Vec::with_capacity(usize::from(desc.levels));
    for level in 0..desc.levels {
        let mut blocks = vec![0u8; usize::try_from(desc.level_bytes(level)).ok()?];
        if image.decode_level_into(level, &mut blocks).is_err() {
            break;
        }
        if desc.format == TextureFormat::Dxta {
            blocks = blocks
                .as_chunks::<8>()
                .0
                .iter()
                .flat_map(|alpha| alpha.iter().chain(&DXTA_COLOUR_HALF).copied())
                .collect();
        }
        levels.push(blocks);
    }
    if levels.is_empty() {
        return None;
    }
    let (width, height) = desc.level_dimensions(0);
    Some(SceneImage::Blocks {
        width,
        height,
        kind,
        expand_as,
        levels,
        dxtn: desc.format == TextureFormat::Dxtn,
    })
}
