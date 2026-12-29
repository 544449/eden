//! Uploads: atlases (the bindless texture array's), geosets into the shared
//! geometry pages.

use std::sync::Arc;

use eden_assets::model::MeshDesc;
use vulkano::{
    buffer::BufferUsage,
    command_buffer::{AutoCommandBufferBuilder, CommandBufferUsage, PrimaryAutoCommandBuffer},
    image::ImageUsage,
};

use super::{
    AtlasId, GpuMesh, MeshPass, OpenPage, Page, pipeline_key, validate_mesh, vertex_bytes_used,
};
use crate::submit::Submit as _;
use crate::{
    error::RenderError,
    texture::{BlockImage, MipChain, StagedImage, upload_blocks, upload_rgba8},
};

/// A vertex page's size. A mesh bigger than this gets a page of its own.
const VERTEX_PAGE_BYTES: u64 = 16 << 20;
/// An index page's size, in `u16` indices (4 MiB).
const INDEX_PAGE_LEN: u64 = 2 << 20;

/// Where a mesh of `vertex_bytes` at `stride` and `index_count` indices would
/// start in a page with `vertex_used` / `index_used` taken, or `None` when it
/// does not fit in `vertex_capacity` / `index_capacity`.
///
/// The vertex start is rounded up to a multiple of the stride **and** of 4:
/// the stride so the base vertex is an exact vertex count, 4 so every `f32`
/// attribute stays 4-byte aligned for Vulkan's attribute-address rule.
fn place(
    stride: u64,
    vertex_bytes: u64,
    index_count: u64,
    used: (u64, u64),
    capacity: (u64, u64),
) -> Option<(u64, u64)> {
    let align = alignment(stride)?;
    let at = used.0.div_ceil(align).checked_mul(align)?;
    let vertex_end = at.checked_add(vertex_bytes)?;
    let index_end = used.1.checked_add(index_count)?;
    (vertex_end <= capacity.0 && index_end <= capacity.1).then_some((at, used.1))
}

/// A vertex start's alignment for `stride`: lcm(stride, 4), without a
/// division -- 4, 2 or 1 copies of the stride.
fn alignment(stride: u64) -> Option<u64> {
    let stride = stride.max(1);
    match stride.checked_rem(4)? {
        0 => Some(stride),
        2 => stride.checked_mul(2),
        _ => stride.checked_mul(4),
    }
}

fn page_error(source: &'static str) -> RenderError {
    RenderError::Vulkan {
        context: "place a mesh in a geometry page",
        source: source.into(),
    }
}

impl MeshPass {
    /// Uploads one composite atlas and returns the handle a
    /// [`MeshDraw`](super::MeshDraw) names it by.
    ///
    /// `pixels` is straight, un-premultiplied `R8G8B8A8`, `4 * width * height`
    /// bytes — exactly what `eden_assets::composite::Atlas::pixels` yields.
    /// **No asset-format type crosses this call**: three scalars and a slice,
    /// which is why the seam set stays at `TextureDesc`, `TextureFormat` and
    /// `MeshDesc` and gains nothing for texturing.
    ///
    /// The copy is *recorded* into `builder` rather than submitted, so a
    /// caller can batch every atlas with the frame that consumes them. The
    /// descriptor set is built immediately and is valid from the moment the
    /// submission completes.
    ///
    /// **A full mip chain is generated on the device from these texels**, and
    /// the halving blits are recorded into the same `builder`, so the caller's
    /// one submission still covers the whole image. Nothing about the call
    /// changes: the levels come from level 0 rather than from the caller,
    /// which is exactly why the seam did not have to grow to carry them. See
    /// `texture.rs`'s module docs for the choice and what it gives up.
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] if `pixels` does not match the
    /// extent, and [`RenderError::Vulkan`] for any allocation, recording or
    /// descriptor failure.
    pub fn upload_atlas(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<AtlasId, RenderError> {
        self.upload_atlas_chain(builder, (width, height, pixels), MipChain::Generated)
    }

    /// [`MeshPass::upload_atlas`] with the mip chain chosen: a frame-written
    /// image (the scene copy, `crate::oit`) keeps one level.
    pub(crate) fn upload_atlas_chain(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        (width, height, pixels): (u32, u32, &[u8]),
        chain: MipChain,
    ) -> Result<AtlasId, RenderError> {
        let view = upload_rgba8(&self.device, builder, width, height, pixels, chain)?;
        Ok(self.register_atlas(view))
    }

    /// [`MeshPass::upload_atlas`] for a texture uploaded as its own `DXTn`
    /// blocks and levels (`texture::upload_blocks`); the caller has checked
    /// [`RenderDevice::supports_bc_textures`](crate::RenderDevice::supports_bc_textures).
    ///
    /// # Errors
    ///
    /// As `texture::upload_blocks`, and as [`MeshPass::upload_atlas`] for the
    /// descriptor.
    pub fn upload_atlas_blocks(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        image: &BlockImage<'_>,
    ) -> Result<AtlasId, RenderError> {
        let view = upload_blocks(&self.device, builder, image)?;
        Ok(self.register_atlas(view))
    }

    /// [`MeshPass::upload_atlas_blocks`] with its own one-shot submit, as
    /// [`MeshPass::upload_atlas_now`].
    ///
    /// # Errors
    ///
    /// As [`MeshPass::upload_atlas_blocks`], plus the submission.
    pub fn upload_atlas_blocks_now(
        &mut self,
        image: &BlockImage<'_>,
    ) -> Result<AtlasId, RenderError> {
        self.submit_now(|pass, builder| pass.upload_atlas_blocks(builder, image))
    }

    /// Holds `view` as this pass's next atlas and returns its handle.
    /// A released slot is reused first, under the generation its release set.
    fn register_atlas(&mut self, view: Arc<vulkano::image::view::ImageView>) -> AtlasId {
        // Recorded into the caller's builder: settled only by `submit_now`
        // or, queued, after its frame (`submit_queued`).
        let reused = self.free_atlases.pop().and_then(|index| {
            *self.atlas_views.get_mut(index)? = Arc::clone(&view);
            *self.atlas_settled.get_mut(index)? = false;
            Some((index, *self.atlas_generations.get(index)?))
        });
        let (index, generation) = reused.unwrap_or_else(|| {
            self.atlas_views.push(view);
            self.atlas_settled.push(false);
            self.atlas_generations.push(0);
            (self.atlas_views.len().saturating_sub(1), 0)
        });
        AtlasId {
            pass: self.id,
            index,
            generation,
        }
    }

    /// The slot `atlas` names in this pass, or `None` for a handle from
    /// another pass or one whose slot was released since: the one lookup every
    /// use of an [`AtlasId`] goes through.
    pub(crate) fn atlas_index(&self, atlas: AtlasId) -> Option<usize> {
        let index = atlas.index_in(self.id)?;
        (self.atlas_generations.get(index) == Some(&atlas.generation)).then_some(index)
    }

    /// Releases `atlases`: each slot drops its image (the white texel takes
    /// its place), leaves the uploads still waiting for it, and is reused by a
    /// later upload under a new generation, so the released handles resolve to
    /// nothing from here on. A handle this pass did not give, or already
    /// released, is skipped. Returns how many were released.
    ///
    /// The images go once the frame in flight has finished
    /// ([`FrameGate::retire`](crate::frame_gate::FrameGate::retire)): its
    /// descriptor sets do not hold a settled one.
    pub(crate) fn release_atlases(&mut self, atlases: impl IntoIterator<Item = AtlasId>) -> usize {
        let mut released = 0_usize;
        let mut retired = Vec::new();
        for atlas in atlases {
            let Some(index) = self.atlas_index(atlas) else {
                continue;
            };
            if let Some(generation) = self.atlas_generations.get_mut(index) {
                *generation = generation.wrapping_add(1);
            }
            if let Some(view) = self.atlas_views.get_mut(index) {
                retired.push(std::mem::replace(view, Arc::clone(&self.white_view)));
            }
            if let Some(settled) = self.atlas_settled.get_mut(index) {
                // The white texel was uploaded and waited for.
                *settled = true;
            }
            self.prepared_atlases.retain(|(held, _)| *held != index);
            self.queued_atlases.retain(|(held, _)| *held != atlas);
            self.submitted_atlases.retain(|held| *held != atlas);
            self.free_atlases.push(index);
            released = released.saturating_add(1);
        }
        if released > 0 {
            // The holders of atlas views (the bindless array, the particles'
            // sets) follow.
            self.atlas_generation = self.atlas_generation.wrapping_add(1);
            self.device.frame_gate().retire(retired);
        }
        released
    }

    /// Uploads one composite atlas with its **own one-shot submit**, and waits
    /// for it.
    ///
    /// The same upload as [`MeshPass::upload_atlas`], for the caller that has
    /// no command buffer to record into. That is the window path: the
    /// composition root loads its subjects when the surface becomes ready and
    /// when a card is clicked, and neither moment is inside a frame — so
    /// threading a builder out to it would mean opening one, holding it across
    /// an asset decode, and submitting it for nothing when the decode failed.
    ///
    /// **The submit-and-wait is the idiom this pass already uses**, for the
    /// white texel in [`MeshPass::with_rig`], and for the same reason: a
    /// descriptor must be complete before anything can bind it. The cost is one
    /// blocking submit per atlas — two or three per character — on a thread
    /// that is already blocked on the archive.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::upload_atlas`], plus [`RenderError::Vulkan`] for the
    /// submission itself.
    pub fn upload_atlas_now(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<AtlasId, RenderError> {
        self.upload_atlas_chain_now((width, height, pixels), MipChain::Generated)
    }

    /// [`MeshPass::upload_atlas_now`] with the mip chain chosen.
    pub(crate) fn upload_atlas_chain_now(
        &mut self,
        (width, height, pixels): (u32, u32, &[u8]),
        chain: MipChain,
    ) -> Result<AtlasId, RenderError> {
        self.submit_now(|pass, builder| {
            pass.upload_atlas_chain(builder, (width, height, pixels), chain)
        })
    }

    /// A new picture for an atlas that is already drawn, without a map load: a
    /// new `R8G8B8A8` image and view under the same handle (the old one may be
    /// `BC1`/`BC2`/`BC3`, so it cannot be rewritten in place), uploaded with
    /// its own submit and waited for, as [`MeshPass::upload_atlas_now`]. The
    /// old view goes once the frame in flight has finished
    /// ([`FrameGate::retire`](crate::frame_gate::FrameGate::retire)).
    ///
    /// **Who follows the new view**: this
    /// pass's own here (its view, the bindless array, the prop
    /// program's); the holders outside it compare `MeshPass::atlas_generation`
    /// (the DX9S record registry, the particles, `Scene` for the classic
    /// DX9S sets).
    ///
    /// # Errors
    ///
    /// As [`MeshPass::upload_atlas_now`]; [`RenderError::Vulkan`] for a
    /// handle this pass did not give, or texels that do not match the extent
    /// (the atlas is then unchanged).
    pub fn replace_atlas_now(
        &mut self,
        id: AtlasId,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<(), RenderError> {
        self.prepare_atlas_now(id, width, height, pixels)?;
        self.commit_prepared_atlases().map(|_| ())
    }

    /// The first
    /// half of [`MeshPass::replace_atlas_now`]: the new image, uploaded and
    /// waited for, and held aside. Nothing drawn changes until
    /// [`MeshPass::commit_prepared_atlases`], so a caller spreads the uploads
    /// over frames and every holder is rebuilt once. A second image for the
    /// same atlas takes the first one's place.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::replace_atlas_now`].
    pub fn prepare_atlas_now(
        &mut self,
        id: AtlasId,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<(), RenderError> {
        self.prepare_atlas_with(id, |device, builder| {
            upload_rgba8(device, builder, width, height, pixels, MipChain::Generated)
        })
    }

    /// [`MeshPass::prepare_atlas_now`] for a texture's own `DXTn` blocks and
    /// levels, as [`MeshPass::upload_atlas_blocks`] takes them (a pack
    /// switched off: the file's own texture comes back).
    ///
    /// # Errors
    ///
    /// As [`MeshPass::upload_atlas_blocks_now`] and
    /// [`MeshPass::replace_atlas_now`].
    pub fn prepare_atlas_blocks_now(
        &mut self,
        id: AtlasId,
        image: &BlockImage<'_>,
    ) -> Result<(), RenderError> {
        self.prepare_atlas_with(id, |device, builder| upload_blocks(device, builder, image))
    }

    /// Uploads a view with `upload`, waits, and holds it for `id`.
    fn prepare_atlas_with(
        &mut self,
        id: AtlasId,
        upload: impl FnOnce(
            &crate::RenderDevice,
            &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        ) -> Result<Arc<vulkano::image::view::ImageView>, RenderError>,
    ) -> Result<(), RenderError> {
        let index = self
            .atlas_index(id)
            .filter(|&index| index < self.atlas_views.len())
            .ok_or(RenderError::Vulkan {
                context: "replace an atlas",
                source: "the handle is not one of this pass's atlases".into(),
            })?;
        self.submit_now(|pass, builder| {
            let view = upload(&pass.device, builder)?;
            pass.prepared_atlases.retain(|(held, _)| *held != index);
            pass.prepared_atlases.push((index, view));
            Ok(id)
        })?;
        Ok(())
    }

    /// Drops the images [`MeshPass::prepare_atlas_now`] holds (a newer
    /// change made them stale). Returns how many.
    pub fn discard_prepared_atlases(&mut self) -> usize {
        let held = self.prepared_atlases.len();
        self.prepared_atlases.clear();
        held
    }

    /// Every prepared image becomes its atlas's view, at
    /// once, and the holders follow (see [`MeshPass::replace_atlas_now`]).
    /// Returns how many atlases changed.
    ///
    /// # Errors
    ///
    /// None today: the per-atlas descriptor set this built is gone
    /// (the bindless array is rebuilt at the next record).
    pub fn commit_prepared_atlases(&mut self) -> Result<usize, RenderError> {
        let mut changed = 0_usize;
        let mut retired = Vec::new();
        while let Some((index, view)) = self.prepared_atlases.pop() {
            // The pass's own view...
            if let Some(held) = self.atlas_views.get_mut(index) {
                retired.push(std::mem::replace(held, view));
            }
            // Its upload was waited for (`prepare_atlas_with`).
            let generation = self.atlas_generations.get(index).copied().unwrap_or(0);
            self.settle(AtlasId {
                pass: self.id,
                index,
                generation,
            });
            changed = changed.saturating_add(1);
        }
        if changed == 0 {
            return Ok(0);
        }
        // The bindless array follows: its registry is keyed by view.
        self.atlas_generation = self.atlas_generation.wrapping_add(1);
        // The old images, once the frame in flight has finished.
        self.device.frame_gate().retire(retired);
        Ok(changed)
    }

    /// How many times an atlas of this pass was replaced
    /// ([`MeshPass::replace_atlas_now`]). A holder of atlas views compares it
    /// with the value it last saw and takes the views again when it moved.
    pub(crate) const fn atlas_generation(&self) -> u64 {
        self.atlas_generation
    }

    /// Records `upload` into a one-shot command buffer, submits it and waits.
    fn submit_now(
        &mut self,
        upload: impl FnOnce(
            &mut Self,
            &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        ) -> Result<AtlasId, RenderError>,
    ) -> Result<AtlasId, RenderError> {
        let device = self.device.clone();
        let id = crate::submit::run_now(
            &device,
            crate::submit::contexts!("the atlas upload"),
            |builder| upload(self, builder),
        )?;
        self.settle(id);
        Ok(id)
    }

    /// Marks `id` settled once its upload's submission has completed.
    /// Settled only while the image rests in the layout its descriptors
    /// name: vulkano's resting layout for a sampled-only image is
    /// `ShaderReadOnlyOptimal` (`untracked` I3).
    fn settle(&mut self, id: AtlasId) {
        let index = self.atlas_index(id);
        let sampled_only = index
            .and_then(|index| self.atlas_views.get(index))
            .is_some_and(|view| {
                view.image()
                    .usage()
                    .difference(ImageUsage::TRANSFER_SRC | ImageUsage::TRANSFER_DST)
                    == ImageUsage::SAMPLED
            });
        if let Some(settled) = index.and_then(|index| self.atlas_settled.get_mut(index)) {
            *settled = sampled_only;
        }
    }

    /// [`MeshPass::upload_atlas_now`] without the wait: the image and its
    /// staged texels now; the copy goes in ONE submission for every queued
    /// atlas at the next frame's start (`MeshPass::submit_queued`), which
    /// the frame's own submission waits for on a semaphore. The handle is
    /// valid at once.
    ///
    /// **Only for a pass whose frames call `MeshPass::submit_queued`**
    /// (the window's and the offscreen map's scene); another pass would
    /// sample an image never written.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::upload_atlas`], less the recording.
    pub fn queue_atlas(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<AtlasId, RenderError> {
        let staged = crate::texture::stage_rgba8(
            &self.device,
            (width, height, pixels),
            MipChain::Generated,
        )?;
        Ok(self.queue_staged(staged))
    }

    /// [`MeshPass::queue_atlas`] for a block texture, as
    /// [`MeshPass::upload_atlas_blocks`].
    ///
    /// # Errors
    ///
    /// As [`MeshPass::upload_atlas_blocks`], less the recording.
    pub fn queue_atlas_blocks(&mut self, image: &BlockImage<'_>) -> Result<AtlasId, RenderError> {
        let staged = crate::texture::stage_blocks(&self.device, image)?;
        Ok(self.queue_staged(staged))
    }

    fn queue_staged(&mut self, staged: StagedImage) -> AtlasId {
        let id = self.register_atlas(Arc::clone(staged.view()));
        self.queued_atlases.push((id, staged));
        id
    }

    /// The frame's start, after the caller waited for every earlier frame:
    /// settles the atlases the last call submitted (they are complete), then
    /// records every queued copy into one command buffer of its own and
    /// submits it, signalling a semaphore. The caller's frame submission
    /// joins the returned future, so its commands wait on that semaphore: a
    /// full memory dependency, and the images already rest in
    /// `ShaderReadOnlyOptimal` (vulkano's end-of-buffer transition), as the
    /// untracked draws require (`untracked` I3). `None`: nothing queued.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a recording or submission failure; the
    /// atlases stay queued for the next frame.
    pub(crate) fn submit_queued(
        &mut self,
    ) -> Result<Option<Box<dyn vulkano::sync::GpuFuture + Send>>, RenderError> {
        use vulkano::sync::GpuFuture as _;

        for id in std::mem::take(&mut self.submitted_atlases) {
            self.settle(id);
        }
        if self.queued_atlases.is_empty() {
            return Ok(None);
        }
        let mut builder = AutoCommandBufferBuilder::primary(
            self.device.command_buffer_allocator(),
            self.device.queue().queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )
        .map_err(RenderError::vulkan("begin the queued atlas uploads"))?;
        for (_, staged) in &self.queued_atlases {
            staged.record(&mut builder)?;
        }
        let command_buffer = builder
            .build()
            .map_err(RenderError::vulkan("build the queued atlas uploads"))?;
        // The frame gate's queued host writes first.
        self.device.frame_gate().apply()?;
        let signalled = vulkano::sync::now(Arc::clone(self.device.device()))
            .then_execute(Arc::clone(self.device.queue()), command_buffer)
            .map_err(RenderError::vulkan("submit the queued atlas uploads"))?
            .signalled("flush the queued atlas uploads")?;
        self.submitted_atlases
            .extend(self.queued_atlases.drain(..).map(|(id, _)| id));
        Ok(Some(signalled.boxed_send()))
    }

    /// How many atlases wait for a frame to upload them.
    #[must_use]
    pub fn queued_atlas_count(&self) -> usize {
        self.queued_atlases.len()
    }

    /// Marks `atlas` as written by frames (the scene copy, `crate::oit`): the
    /// bindless array keeps tracking it, so vulkano orders those writes
    /// before its reads.
    pub(crate) fn mark_frame_written(&mut self, atlas: AtlasId) {
        if let Some(settled) = self
            .atlas_index(atlas)
            .and_then(|index| self.atlas_settled.get_mut(index))
        {
            *settled = false;
        }
    }

    /// Every atlas this pass holds (released slots are not).
    pub(crate) fn held_atlases(&self) -> Vec<AtlasId> {
        let free: std::collections::HashSet<usize> = self.free_atlases.iter().copied().collect();
        self.atlas_generations
            .iter()
            .enumerate()
            .filter(|(index, _)| !free.contains(index))
            .map(|(index, &generation)| AtlasId {
                pass: self.id,
                index,
                generation,
            })
            .collect()
    }

    /// How many atlases this pass holds (released slots are not counted).
    #[must_use]
    pub fn atlas_count(&self) -> usize {
        self.atlas_views
            .len()
            .saturating_sub(self.free_atlases.len())
    }

    /// The device this pass uploads to.
    pub(crate) const fn device(&self) -> &crate::RenderDevice {
        &self.device
    }

    /// Validates one geoset LOD and copies it to the device.
    ///
    /// `vertices` is the geoset's whole vertex block and `indices` is the one
    /// LOD's index range — exactly what
    /// `Geoset::vertex_bytes()` and `index_bytes()[2 * lod.start .. 2 *
    /// lod.end]` yield.
    ///
    /// **Every check here is what makes the `draw_indexed` below sound.**
    /// `eden-assets` has no index-range validator — `geoset.rs` exposes
    /// `indices()`, `lod_range()` and `check_group_indices()` and nothing that
    /// bounds an index against `vertex_count` — so this check is the
    /// renderer's, over untrusted archive bytes.
    ///
    /// An `index_count` that is not a multiple of three is **logged and not
    /// refused**: the driver draws `floor(n / 3)` triangles, the format's own
    /// docs say one triangle list spanning all groups, and refusing here
    /// would degrade a whole character to nothing over a condition never
    /// observed.
    ///
    /// # Errors
    ///
    /// [`RenderError::UnsupportedIndexWidth`], [`RenderError::AttributePastStride`],
    /// [`RenderError::EmptyMesh`], [`RenderError::MeshBufferTooSmall`],
    /// [`RenderError::MeshIndexOutOfRange`], and [`RenderError::Vulkan`] for
    /// an allocation failure.
    pub fn upload_mesh(
        &self,
        desc: MeshDesc,
        vertices: &[u8],
        indices: &[u8],
    ) -> Result<GpuMesh, RenderError> {
        let decoded = validate_mesh(desc, vertices, indices)?;
        let used = vertex_bytes_used(desc)?;

        if desc.texcoord0_offset.is_none() {
            // DEBUG for the same reason as the normal below: a geoset without
            // `GR_FVF_TEXCOORD0` is a legitimate format case, and it draws at
            // its flat base colour rather than sampling positions as UVs.
            tracing::debug!(
                stride = desc.stride.get(),
                vertex_count = desc.vertex_count,
                "geoset carries no texcoord set 0; drawing it untextured"
            );
        }

        if desc.normal_offset.is_none() {
            // DEBUG and not WARN: a geoset without `GR_FVF_NORMAL` is a
            // legitimate format case, not a defect. It draws as
            // flat FULL colour at a fixed shade of 1.0,
            // never black and never skipped -- and the report exists so the
            // condition is legible rather than inferred from the picture.
            tracing::debug!(
                stride = desc.stride.get(),
                vertex_count = desc.vertex_count,
                "geoset carries no normal attribute; drawing it at flat full colour"
            );
        }

        // `unwrap_or(0)` and NOT `u32::MAX`: this number is the draw's index
        // count, so a clamp in the wrong direction would ask the GPU to
        // dereference 4 billion indices from a buffer that has none. It is
        // unreachable -- `validate_mesh` bounded the count against the byte
        // length -- and it clamps toward drawing nothing anyway, which is the
        // direction the SAFETY argument below wants.
        let index_count = u32::try_from(decoded.len()).unwrap_or(0);
        let vertex_bytes =
            u64::try_from(used).map_err(|_| page_error("vertex bytes exceed u64"))?;
        let (page, at, first) = self.reserve(
            u64::from(desc.stride.get()),
            vertex_bytes,
            u64::from(index_count),
        )?;
        let vertex_end = at
            .checked_add(vertex_bytes)
            .ok_or_else(|| page_error("the vertex slice end overflows"))?;
        let index_end = first
            .checked_add(u64::from(index_count))
            .ok_or_else(|| page_error("the index slice end overflows"))?;
        let vertex_slice = page.vertices.clone().slice(at..vertex_end);
        let index_slice = page.indices.clone().slice(first..index_end);
        // A frame in flight holds the whole page (its tracked
        // draws bind it), and vulkano refuses a write into it until then
        // (deferred past it; the mesh is first drawn by a frame
        // submitted after the write).
        // Host-visible pages: write this mesh's bytes into its own ranges.
        // Nothing reads them yet -- the mesh is not drawn until it is returned
        // -- and vulkano refuses rather than tears if a range were in use.
        // `take(used)`'s bytes: the first `used`, or all when shorter.
        let gate = self.device.frame_gate();
        gate.write_prefix(
            &vertex_slice,
            vertices.get(..used).unwrap_or(vertices).to_vec(),
            "write a mesh into its vertex page",
        )?;
        gate.write_prefix(&index_slice, decoded, "write mesh indices into their page")?;
        let stride = u64::from(desc.stride.get()).max(1);
        Ok(GpuMesh {
            vertices: vertex_slice,
            indices: index_slice,
            page,
            first_index: u32::try_from(first)
                .map_err(|_| page_error("the first index exceeds u32"))?,
            // `place` put `at` on a stride multiple, so this is exact.
            base_vertex: at
                .checked_div(stride)
                .and_then(|v| u32::try_from(v).ok())
                .filter(|v| i32::try_from(*v).is_ok())
                .ok_or_else(|| page_error("the base vertex exceeds i32"))?,
            key: pipeline_key(desc),
            index_count,
            has_normal: desc.normal_offset.is_some(),
            sways: false,
            character_light: 0,
            character_zone: 0,
            outside_prepass: 0,
            wrap: 0,
            two_sided: 0,
            light_after: 0,
            no_directional: 0,
            baked_shade: 0,
            painted: 0,
            layered: 0,
            cluster_lit: 0,
            unhazed: 0,
            scattered: 0,
            has_texcoord: desc.texcoord0_offset.is_some(),
        })
    }

    /// Room for one mesh in the open page, opening a new one when it does not
    /// fit: the page, and where the mesh's vertices (bytes) and indices start.
    fn reserve(
        &self,
        stride: u64,
        vertex_bytes: u64,
        index_count: u64,
    ) -> Result<(Arc<Page>, u64, u64), RenderError> {
        let mut open = self
            .open_page
            .lock()
            .map_err(|_| page_error("the page cursor lock is poisoned"))?;
        if let Some(current) = open.as_mut() {
            let capacity = (current.page.vertices.len(), current.page.indices.len());
            if let Some((at, first)) = place(
                stride,
                vertex_bytes,
                index_count,
                (current.vertex_used, current.index_used),
                capacity,
            ) {
                current.vertex_used = at.saturating_add(vertex_bytes);
                current.index_used = first.saturating_add(index_count);
                return Ok((Arc::clone(&current.page), at, first));
            }
        }
        // A fresh page, big enough for this mesh even if it exceeds the page
        // size.
        let page = self.new_page(vertex_bytes, index_count)?;
        *open = Some(OpenPage {
            page: Arc::clone(&page),
            vertex_used: vertex_bytes,
            index_used: index_count,
        });
        Ok((page, 0, 0))
    }

    /// A page of at least `vertex_bytes` and `index_count`, and of at least
    /// the page size. `max(1)` inside: vulkano refuses a zero-length buffer.
    fn new_page(&self, vertex_bytes: u64, index_count: u64) -> Result<Arc<Page>, RenderError> {
        Ok(Arc::new(Page {
            vertices: crate::host_buffer::written_slice::<u8>(
                self.device.memory_allocator(),
                BufferUsage::VERTEX_BUFFER,
                vertex_bytes.max(VERTEX_PAGE_BYTES),
                "allocate a vertex page",
            )?,
            indices: crate::host_buffer::written_slice::<u16>(
                self.device.memory_allocator(),
                BufferUsage::INDEX_BUFFER,
                index_count.max(INDEX_PAGE_LEN),
                "allocate an index page",
            )?,
        }))
    }

    /// Makes room for `meshes` -- each `(desc, index count)` as
    /// [`MeshPass::upload_mesh`] will be handed it -- in ONE page: the open
    /// page if it can take them all, else a fresh page sized to them.
    ///
    /// **Why:** the bindless path cuts its indirect stream wherever two
    /// consecutive draws sit in different pages, and a painter-sorted band
    /// keeps the caller's order, so draws spread over pages switch buffers
    /// between most runs. Map 34270's props and foliage filled five 16 MiB
    /// pages: 184 indirect commands, 183 buffer binds, and vulkano's `build()`
    /// costs per command (31.5 ms). In one page: 41 commands, 10.7 ms, the
    /// same pixels (headless bench).
    ///
    /// A hint, not a contract: a failed allocation is logged and the uploads
    /// then open ordinary pages, drawing the same picture.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the page cursor's lock is poisoned.
    pub fn reserve_geometry(
        &self,
        meshes: impl IntoIterator<Item = (MeshDesc, u64)>,
    ) -> Result<(), RenderError> {
        // Each mesh's vertices plus the most `place` can pad before them.
        let (vertex_bytes, index_count) =
            meshes
                .into_iter()
                .fold((0_u64, 0_u64), |(vertex_bytes, index_count), (desc, n)| {
                    let stride = u64::from(desc.stride.get());
                    let padded = u64::from(desc.vertex_count)
                        .saturating_mul(stride)
                        .saturating_add(alignment(stride).unwrap_or(u64::MAX));
                    (
                        vertex_bytes.saturating_add(padded),
                        index_count.saturating_add(n),
                    )
                });
        let mut open = self
            .open_page
            .lock()
            .map_err(|_| page_error("the page cursor lock is poisoned"))?;
        if let Some(current) = open.as_ref() {
            let vertex_end = current.vertex_used.saturating_add(vertex_bytes);
            let index_end = current.index_used.saturating_add(index_count);
            if vertex_end <= current.page.vertices.len() && index_end <= current.page.indices.len()
            {
                return Ok(());
            }
        }
        match self.new_page(vertex_bytes, index_count) {
            Ok(page) => {
                *open = Some(OpenPage {
                    page,
                    vertex_used: 0,
                    index_used: 0,
                });
            }
            Err(error) => tracing::warn!(
                vertex_bytes,
                index_count,
                %error,
                "could not allocate one geometry page for the batch; uploading into ordinary pages"
            ),
        }
        Ok(())
    }
}
