//! The scene's atlases: upload, prepare and commit, the queued atlases, and
//! the scene colour copy.

use std::sync::Arc;

use crate::{error::RenderError, mesh::AtlasId};

use super::{SCENE_COPY_EXTENT, Scene};

impl Scene {
    /// Whether `atlas` still names an atlas of this scene: `false` once its
    /// subject's clear released it, or for another scene's handle.
    #[must_use]
    pub fn has_atlas(&self, atlas: AtlasId) -> bool {
        self.pass.atlas_index(atlas).is_some()
    }

    /// The atlases this scene holds (released ones not counted).
    #[must_use]
    pub fn atlas_count(&self) -> usize {
        self.pass.atlas_count()
    }

    /// Uploads one composite atlas and returns the handle [`Scene::load`] names
    /// it by.
    ///
    /// `pixels` is straight, un-premultiplied `R8G8B8A8`, `4 * width * height`
    /// bytes. **Three scalars and a slice**: no asset-format type crosses this
    /// call, which is why texturing the window adds nothing to
    /// the seam set.
    ///
    /// Upload every atlas a subject needs **before** loading its parts, then
    /// pass the returned handle to [`Scene::load`] for each part whose material
    /// names that slot. The renderer never learns what a slot is; it only
    /// hands back a name for what it holds.
    ///
    /// # Freed with the subject, and a freed handle names nothing
    ///
    /// [`Scene::clear_subject`] releases the atlases its removed parts named
    /// and no remaining part names. A released slot is reused by a later
    /// upload under a new generation, so a handle kept past the clear resolves
    /// to nothing ([`Scene::has_atlas`] says so) rather than to somebody
    /// else's texels — the defect class `MeshDraw::atlas` exists to prevent.
    /// A caller that caches handles across a clear checks [`Scene::has_atlas`]
    /// before reusing one.
    ///
    /// The sibling defect — a handle from *another* [`Scene`]'s pass, which
    /// indexes into this one's atlases just as cleanly — is refused by the
    /// pass tag [`AtlasId`] carries, and that one *is* enforced by the type.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::upload_atlas_now`](crate::MeshPass::upload_atlas_now).
    pub fn upload_atlas(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<AtlasId, RenderError> {
        self.pass.upload_atlas_now(width, height, pixels)
    }

    /// A new
    /// `R8G8B8A8` picture for atlas `id`, in place, without a map load
    /// (`MeshPass::replace_atlas_now`). Only parts drawn by the
    /// translated DX9S record form show it.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::replace_atlas_now`](crate::MeshPass::replace_atlas_now).
    pub fn replace_atlas(
        &mut self,
        id: AtlasId,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<(), RenderError> {
        self.pass.replace_atlas_now(id, width, height, pixels)?;
        // The shadow pass keeps its rigid caster lists, cut-out views
        // included, while this serial stands.
        self.placements_changed();
        Ok(())
    }

    /// The first half of
    /// [`Scene::replace_atlas`]: uploads the new picture and holds it aside;
    /// nothing drawn changes until [`Scene::commit_atlases`]. One blocking
    /// upload a call, so a caller spends its frame budget on a few.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::prepare_atlas_now`](crate::MeshPass::prepare_atlas_now).
    pub fn prepare_atlas(
        &mut self,
        id: AtlasId,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<(), RenderError> {
        self.pass.prepare_atlas_now(id, width, height, pixels)
    }

    /// [`Scene::prepare_atlas`] for a texture's own blocks (after
    /// [`Scene::accepts_blocks`], a full chain), as
    /// [`Scene::upload_atlas_blocks`].
    ///
    /// # Errors
    ///
    /// As [`MeshPass::prepare_atlas_blocks_now`](crate::MeshPass::prepare_atlas_blocks_now).
    pub fn prepare_atlas_blocks(
        &mut self,
        id: AtlasId,
        image: &crate::BlockImage<'_>,
    ) -> Result<(), RenderError> {
        self.pass.prepare_atlas_blocks_now(id, image)
    }

    /// Every picture [`Scene::prepare_atlas`] holds becomes its atlas's, in
    /// one step. Returns how many atlases changed.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::commit_prepared_atlases`](crate::MeshPass::commit_prepared_atlases).
    pub fn commit_atlases(&mut self) -> Result<usize, RenderError> {
        let changed = self.pass.commit_prepared_atlases()?;
        if changed > 0 {
            // The shadow pass's kept caster lists hold the old views.
            self.placements_changed();
        }
        Ok(changed)
    }

    /// Drops what [`Scene::prepare_atlas`] holds (a newer change replaced
    /// it). Returns how many pictures.
    pub fn discard_prepared_atlases(&mut self) -> usize {
        self.pass.discard_prepared_atlases()
    }

    /// Whether [`Scene::upload_atlas_blocks`] may be called: the device
    /// samples BC1/BC2/BC3
    /// ([`RenderDevice::supports_bc_textures`](crate::RenderDevice::supports_bc_textures)).
    /// `false`: upload the RGBA8 texels.
    #[must_use]
    pub fn accepts_blocks(&self) -> bool {
        self.pass.device().supports_bc_textures()
    }

    /// The frame's prepare workers (`RenderDevice::workers`), for work done
    /// before the record; `None` runs it on the calling thread.
    #[must_use]
    pub fn prepare_workers(&self) -> Option<crate::Workers<'_>> {
        self.pass.device().workers().map(crate::Workers)
    }

    /// [`Scene::upload_atlas`] for a texture uploaded as its own `DXTn` blocks
    /// and full chain, as the client uploads it. Only after
    /// [`Scene::accepts_blocks`], and only for a
    /// [`BlockImage::full_chain`](crate::BlockImage::full_chain).
    ///
    /// # Errors
    ///
    /// As [`MeshPass::upload_atlas_blocks_now`](crate::MeshPass::upload_atlas_blocks_now).
    pub fn upload_atlas_blocks(
        &mut self,
        image: &crate::BlockImage<'_>,
    ) -> Result<AtlasId, RenderError> {
        self.pass.upload_atlas_blocks_now(image)
    }

    /// [`Scene::upload_atlas`] without its blocking wait: the copies of
    /// every queued atlas go in one submission at the next frame's start,
    /// which the frame waits for on a semaphore (`MeshPass::queue_atlas`).
    /// For a scene drawn by [`WindowUi`](crate::WindowUi) or
    /// [`OffscreenMap`](crate::offscreen_map::OffscreenMap), whose frames
    /// submit the queue; a part may name the atlas at once.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::queue_atlas`](crate::MeshPass::queue_atlas).
    pub fn queue_atlas(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<AtlasId, RenderError> {
        self.pass.queue_atlas(width, height, pixels)
    }

    /// [`Scene::queue_atlas`] for a block texture, as
    /// [`Scene::upload_atlas_blocks`].
    ///
    /// # Errors
    ///
    /// As [`MeshPass::queue_atlas_blocks`](crate::MeshPass::queue_atlas_blocks).
    pub fn queue_atlas_blocks(
        &mut self,
        image: &crate::BlockImage<'_>,
    ) -> Result<AtlasId, RenderError> {
        self.pass.queue_atlas_blocks(image)
    }

    /// The frame's start, after every earlier frame was waited for: the
    /// queued atlases' copies in their own submission
    /// (`MeshPass::submit_queued`), whose future the frame's submission
    /// joins. `None`: nothing queued.
    ///
    /// # Errors
    ///
    /// As `MeshPass::submit_queued`.
    pub(crate) fn submit_queued_atlases(
        &mut self,
    ) -> Result<Option<Box<dyn vulkano::sync::GpuFuture + Send>>, RenderError> {
        self.pass.submit_queued()
    }

    /// How many [`Scene::queue_atlas`] atlases wait for a frame.
    #[must_use]
    pub fn queued_atlas_count(&self) -> usize {
        self.pass.queued_atlas_count()
    }

    /// The scene copy a refraction program samples (blit slot 5,
    /// the heat haze): a fixed [`SCENE_COPY_EXTENT`] atlas, black until the
    /// first frame with the OIT pair blits the scene colour into it
    /// (`crate::oit`). Made on the first ask.
    ///
    /// # Errors
    ///
    /// As [`Scene::upload_atlas`].
    pub fn scene_copy_atlas(&mut self) -> Result<AtlasId, RenderError> {
        if let Some(id) = self.scene_copy {
            return Ok(id);
        }
        let [width, height] = SCENE_COPY_EXTENT;
        let texels = usize::try_from(width.saturating_mul(height)).unwrap_or(0);
        let black = [0_u8, 0, 0, u8::MAX].repeat(texels);
        let id = self
            .pass
            .upload_atlas_chain_now((width, height, &black), crate::texture::MipChain::Single)?;
        self.pass.mark_frame_written(id);
        self.scene_copy = Some(id);
        Ok(id)
    }

    /// [`Scene::scene_copy_atlas`]'s image, once made.
    pub(crate) fn scene_copy_view(&self) -> Option<Arc<vulkano::image::view::ImageView>> {
        self.pass
            .atlas_view(self.scene_copy?)
            .map(|(view, _)| Arc::clone(view))
    }
}
