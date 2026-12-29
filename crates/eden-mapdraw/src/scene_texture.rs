//! Uploading a decoded scene texture: as the file's own `DXTn` blocks when the
//! client uploads that format as one and the device samples it, else as
//! expanded `R8G8B8A8`.
//!
//! Eden-original; the per-format choice is `eden_client`'s
//! (`geometry::atlas::load_scene_image`).

use eden_client::scene::geometry::{SceneTexture, TextureBlocks};
use eden_render::{AtlasId, BlockFormat, BlockImage, RenderError, Scene};

/// Uploads `texture` to `scene` and returns its atlas.
///
/// A block texture whose file carries fewer levels than the full chain takes
/// the RGBA8 path with the generated 2:1 chain: the client creates
/// the full chain and fills the missing levels on the CPU (its mip
/// generation), never clamping. Eden's
/// GPU box filter stands in for its shrink re-encode (no CPU encoder for a
/// case no archive map shows).
///
/// # Errors
///
/// As [`Scene::upload_atlas`] / [`Scene::upload_atlas_blocks`].
pub fn upload(scene: &mut Scene, texture: &SceneTexture) -> Result<AtlasId, RenderError> {
    let atlas = if let Some(image) = block_image(texture)
        && image.full_chain()
        && scene.accepts_blocks()
    {
        scene.upload_atlas_blocks(&image)?
    } else {
        scene.upload_atlas(texture.width(), texture.height(), texture.pixels())?
    };
    record(texture, atlas, false);
    Ok(atlas)
}

/// One texture [`upload`] or [`queue`] handed to a scene,
/// for `crate::mod_swap` (a texture pack list change replaces it in place).
#[derive(Clone, Copy, Debug)]
pub struct Uploaded {
    /// The texture's file.
    pub file: u32,
    /// The atlas that draws it.
    pub atlas: AtlasId,
    /// Whether its decode came out as RGBA: a pack's replacement, or a file
    /// that is no block texture. The file's own blocks otherwise.
    pub rgba: bool,
    /// An agent, NPC or item model's texture ([`queue_model`]): a Texture
    /// quality change replaces it in place (the map's own are uploaded again
    /// with the map).
    pub model: bool,
}

/// The textures uploaded since the last [`forget`], and how many times
/// [`forget`] ran.
static UPLOADED: std::sync::Mutex<(Vec<Uploaded>, u64)> = std::sync::Mutex::new((Vec::new(), 0));

/// Notes `texture`'s atlas.
fn record(texture: &SceneTexture, atlas: AtlasId, model: bool) {
    if let Ok(mut held) = UPLOADED.lock() {
        held.0.push(Uploaded {
            file: texture.file_id(),
            atlas,
            rgba: texture.blocks().is_none(),
            model,
        });
    }
}

/// A map load begins: the textures noted so far belong to what is being
/// dropped (their atlases stay uploaded, unnamed).
pub fn forget() {
    if let Ok(mut held) = UPLOADED.lock() {
        held.0.clear();
        held.1 = held.1.wrapping_add(1);
    }
}

/// The model textures among `noted` ([`Uploaded::model`]).
pub fn models_of(noted: &[Uploaded]) -> Vec<Uploaded> {
    noted.iter().copied().filter(|n| n.model).collect()
}

/// Notes `kept` again after a [`forget`] that did not drop what they draw:
/// the shown map uploaded again for a quality change keeps its agents.
pub fn renote(kept: &[Uploaded]) {
    if let Ok(mut held) = UPLOADED.lock() {
        held.0.extend_from_slice(kept);
    }
}

/// The textures noted since the last [`forget`], and that call's count (a
/// reader holding an older count holds another map's textures).
pub fn uploaded() -> (Vec<Uploaded>, u64) {
    UPLOADED
        .lock()
        .map_or_else(|_| (Vec::new(), 0), |held| held.clone())
}

/// [`forget`]'s count.
pub fn epoch() -> u64 {
    UPLOADED.lock().map_or(0, |held| held.1)
}

/// `atlas` now shows an RGBA decode (`rgba`) or its file's own blocks.
pub fn set_rgba(atlas: AtlasId, rgba: bool) {
    if let Ok(mut held) = UPLOADED.lock() {
        for noted in held.0.iter_mut().filter(|noted| noted.atlas == atlas) {
            noted.rgba = rgba;
        }
    }
}

/// `texture`'s new picture for `atlas`, uploaded and held
/// aside ([`Scene::prepare_atlas`]; the caller commits): its blocks where
/// [`upload`] would send blocks, its RGBA texels otherwise.
///
/// # Errors
///
/// As [`Scene::prepare_atlas`] / [`Scene::prepare_atlas_blocks`].
pub fn prepare(
    scene: &mut Scene,
    atlas: AtlasId,
    texture: &SceneTexture,
) -> Result<(), RenderError> {
    if let Some(image) = block_image(texture)
        && image.full_chain()
        && scene.accepts_blocks()
    {
        return scene.prepare_atlas_blocks(atlas, &image);
    }
    scene.prepare_atlas(atlas, texture.width(), texture.height(), texture.pixels())
}

/// [`upload`] without its blocking wait: the copy goes in one submission
/// with every other queued atlas at the next frame's start, which the frame
/// waits for on the GPU ([`Scene::queue_atlas`]). For the window's and the
/// offscreen map's scene, whose frames submit the queue.
///
/// # Errors
///
/// As [`Scene::queue_atlas`] / [`Scene::queue_atlas_blocks`].
pub fn queue(scene: &mut Scene, texture: &SceneTexture) -> Result<AtlasId, RenderError> {
    queue_noted(scene, texture, false)
}

/// [`queue`] for an agent, NPC or item model's texture ([`Uploaded::model`]).
///
/// # Errors
///
/// As [`queue`].
pub fn queue_model(scene: &mut Scene, texture: &SceneTexture) -> Result<AtlasId, RenderError> {
    queue_noted(scene, texture, true)
}

fn queue_noted(
    scene: &mut Scene,
    texture: &SceneTexture,
    model: bool,
) -> Result<AtlasId, RenderError> {
    let atlas = if let Some(image) = block_image(texture)
        && image.full_chain()
        && scene.accepts_blocks()
    {
        scene.queue_atlas_blocks(&image)?
    } else {
        scene.queue_atlas(texture.width(), texture.height(), texture.pixels())?
    };
    record(texture, atlas, model);
    Ok(atlas)
}

/// Expands `texture`'s RGBA8 texels now when [`upload`] / [`queue`] will read
/// them (a block texture short of its full chain): a caller off the
/// frame thread (the agent-model worker) takes the expansion off it.
pub fn expand_for_upload(texture: &SceneTexture) {
    if block_image(texture).is_some_and(|image| !image.full_chain()) {
        let _ = texture.pixels();
    }
}

/// The renderer's block format for `kind` (the shore's
/// foam takes it too, `map_shot`).
pub const fn block_format(kind: TextureBlocks) -> BlockFormat {
    match kind {
        TextureBlocks::Bc1 => BlockFormat::Bc1,
        TextureBlocks::Bc2 => BlockFormat::Bc2,
        TextureBlocks::Bc3 => BlockFormat::Bc3,
    }
}

/// `texture`'s blocks as the renderer takes them.
fn block_image(texture: &SceneTexture) -> Option<BlockImage<'_>> {
    let (kind, levels) = texture.blocks()?;
    Some(BlockImage {
        format: block_format(kind),
        width: texture.width(),
        height: texture.height(),
        levels,
    })
}

/// `"BC1 a, BC2 b, BC3 c, BC3 (DXTN) d, RGBA e; f block textures carry fewer
/// levels than their full chain (RGBA8, generated chain)"` over `textures` —
/// how a map's textures split between the two paths.
pub fn census<'a>(textures: impl IntoIterator<Item = &'a SceneTexture>) -> String {
    let mut counts = [0_usize; 5];
    let mut short = 0_usize;
    let mut seen = std::collections::BTreeSet::new();
    for texture in textures {
        if !seen.insert(texture.file_id()) {
            continue;
        }
        let image = block_image(texture);
        let slot = match texture.blocks() {
            Some(_) if image.as_ref().is_some_and(|image| !image.full_chain()) => {
                short = short.saturating_add(1);
                4
            }
            Some((TextureBlocks::Bc1, _)) => 0,
            Some((TextureBlocks::Bc2, _)) => 1,
            Some((TextureBlocks::Bc3, _)) if texture.is_dxtn() => 3,
            Some((TextureBlocks::Bc3, _)) => 2,
            None => 4,
        };
        if let Some(n) = counts.get_mut(slot) {
            *n = n.saturating_add(1);
        }
    }
    let [bc1, bc2, bc3, dxtn, rgba] = counts;
    format!(
        "BC1 {bc1}, BC2 {bc2}, BC3 {bc3}, BC3 (DXTN) {dxtn}, RGBA {rgba}; {short} block textures \
         carry fewer levels than their full chain (RGBA8, generated chain)"
    )
}
