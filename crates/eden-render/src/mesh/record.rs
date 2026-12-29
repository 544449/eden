//! The per-record halves the bindless record shares: per-frame camera and
//! palettes, and the stage table (the classic loop is gone).

use vulkano::{
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    pipeline::graphics::viewport::Viewport,
};

use super::stage_program::{UV_BLOCK_WORD, uv_transform_block};
use super::{
    AtlasId, MAX_TSS_STAGES, MeshDraw, MeshPass, RECORD_WORDS, RecordStats, StageClamp,
    StageMaterial, StageProgram, legacy_record, palette, stage_buffer, words_rows,
};
use crate::{camera::Camera, error::RenderError};

/// Stage-table rows per record (`words_rows`): the shaders read record `r`
/// at rows `3r..3r + 3`.
const ROWS_PER_RECORD: usize = 3;

/// `draw` as one of its instances: the instance's model, its opacity times
/// the draw's.
pub(super) fn placed_one<'a>(draw: &MeshDraw<'a>, instance: &super::DrawInstance) -> MeshDraw<'a> {
    MeshDraw {
        transform: instance.transform,
        alpha: super::DrawAlpha {
            opacity: draw.alpha.opacity * instance.opacity,
            ..draw.alpha
        },
        ..*draw
    }
}

impl MeshPass {
    /// Places the next records' viewport at `origin` (framebuffer pixels)
    /// instead of `[0, 0]`; the extent passed to `record` stays its size. For a
    /// UI viewport slot (`ui_viewport`); reset it to `[0, 0]` after.
    pub(crate) fn set_viewport_origin(&mut self, origin: [f32; 2]) {
        self.viewport_origin = origin;
    }

    /// [`viewport`] of `extent`, at [`MeshPass::set_viewport_origin`]'s origin.
    pub(crate) fn viewport_at(&self, extent: [u32; 2]) -> Result<Viewport, RenderError> {
        Ok(Viewport {
            offset: self.viewport_origin,
            ..viewport(extent)?
        })
    }

    /// Records the draws into a render pass the caller has already begun,
    /// through the bindless record ([`MeshPass::record_bindless`]; the classic
    /// loop is gone). The record packs the draws
    /// by pipeline; a test that needs the caller's order (a reversed list
    /// proving the depth buffer) sets [`MeshPass::set_direct_record`].
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any pipeline or recording failure.
    pub fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        camera: &Camera,
        draws: &[MeshDraw<'_>],
    ) -> Result<(), RenderError> {
        self.record_bindless(builder, extent, camera, draws)
    }

    /// Each stage slot's texture as a bindless array index (`0` = the white
    /// texel, `1 + atlas`) and the slot-present mask the shaders read. A mesh
    /// with no texcoord samples nothing, as before; a handle from another
    /// pass, or a released one, resolves to nothing (`MeshPass::atlas_index`).
    fn slot_textures(&self, draw: &MeshDraw<'_>) -> ([u32; MAX_TSS_STAGES], u8) {
        let mut indices = [0u32; MAX_TSS_STAGES];
        let mut present = 0u8;
        // A legacy draw with no texcoord samples nothing, as before; a stage
        // program names its own texcoords (generated ones need none) and
        // `eden-client` refuses one that samples a set the mesh lacks.
        if draw.stages.is_none() && !draw.mesh.has_texcoord {
            return (indices, present);
        }
        let resolve = |id: Option<AtlasId>| {
            id.and_then(|id| self.atlas_index(id))
                .filter(|&index| index < self.atlas_views.len())
                .and_then(|index| u32::try_from(index).ok()?.checked_add(1))
        };
        let slots = draw
            .stages
            .map_or([draw.atlas, None, None, None, None, None, None], |m| {
                m.textures
            });
        for ((slot, id), bit) in indices.iter_mut().zip(slots).zip(0u8..) {
            if let Some(index) = resolve(id) {
                *slot = index;
                present |= 1 << bit;
            }
        }
        (indices, present)
    }

    /// The draw's [`StageProgram::words`]: its own program, or
    /// [`StageProgram::LEGACY`].
    fn stage_words(draw: &MeshDraw<'_>, present: u8, clamp: StageClamp) -> [u32; RECORD_WORDS] {
        draw.stages.map_or(
            StageProgram::LEGACY.words(present, StageMaterial::WHITE, clamp),
            |m| m.program.words(present, m.tfactor, clamp),
        )
    }

    /// Packs and uploads the stage table: per draw, its slot
    /// textures and its record. Records 0/1 are the legacy program with and
    /// without a slot-0 texture; staged programs are deduplicated after them.
    pub(super) fn upload_stage_table(
        &mut self,
        draws: &[MeshDraw<'_>],
    ) -> Result<Vec<([u32; MAX_TSS_STAGES], u32)>, RenderError> {
        let mut rows: Vec<[u32; 4]> = legacy_record(self.stage_clamp).to_vec();
        // Keyed by the record AND its UV-transform block: a scrolling
        // material's block changes every frame and must not alias another's.
        let mut seen: crate::fast_hash::FastMap<([u32; RECORD_WORDS], Vec<[u32; 4]>), u32> =
            crate::fast_hash::FastMap::default();
        let mut out = Vec::with_capacity(draws.len());
        for draw in draws {
            let (textures, present) = self.slot_textures(draw);
            let record = if let Some(material) = draw.stages {
                let mut words = Self::stage_words(draw, present, self.stage_clamp);
                let block = uv_transform_block(&mut words, material);
                // Records sit at `record * 3` rows; a block follows its
                // record and is padded so the next record stays aligned.
                let next = rows
                    .len()
                    .checked_div(ROWS_PER_RECORD)
                    .and_then(|r| u32::try_from(r).ok())
                    .unwrap_or(u32::MAX);
                let record = *seen.entry((words, block.clone())).or_insert(next);
                if record == next {
                    if !block.is_empty() {
                        // The row right after this record's own rows.
                        let rows_per = u32::try_from(ROWS_PER_RECORD).unwrap_or(u32::MAX);
                        let first = next.saturating_add(1).saturating_mul(rows_per);
                        if let Some(word) = words.get_mut(UV_BLOCK_WORD) {
                            *word = first;
                        }
                    }
                    rows.extend(words_rows(words));
                    rows.extend(block.iter().copied());
                    while rows.len().checked_rem(ROWS_PER_RECORD) != Some(0) {
                        rows.push([0; 4]);
                    }
                }
                record
            } else {
                u32::from(present & 1 == 0)
            };
            out.push((textures, record));
        }
        let needed = u64::try_from(rows.len()).unwrap_or(u64::MAX);
        if needed > self.stage_buffer.len() {
            self.stage_buffer = stage_buffer(&self.device, &rows)?;
            self.rebuild_set_one()?;
        } else {
            // Behind the frame gate (deferred while a frame may
            // still read it).
            self.device.frame_gate().write_prefix(
                &self.stage_buffer,
                rows,
                "write the mesh stage table",
            )?;
        }
        Ok(out)
    }

    /// What the last [`MeshPass::record`] did.
    #[must_use]
    pub const fn last_stats(&self) -> RecordStats {
        self.stats
    }

    /// Writes the frame's camera and binds its palettes' buffer: the
    /// per-frame half both [`MeshPass::record`] and the bindless
    /// `record_bindless` share.
    pub(super) fn prepare_frame(
        &mut self,
        camera: &Camera,
        draws: &[MeshDraw<'_>],
    ) -> Result<Vec<palette::Pal>, RenderError> {
        // The view-projection is written ONCE, before the loop, into the
        // per-frame uniform every descriptor set already points at. It is a
        // per-frame fact and it is now stored as one; see `CameraUniform` for
        // why it stopped being a push constant.
        //
        // **This makes one `record` call the unit of one camera.** Two calls
        // into the same command buffer with different cameras would both land
        // before the submission and the second would win, silently, for both
        // sets of draws. Nothing in this crate does that — `Scene::record` is
        // called once per frame — and the alternative, a buffer per call, buys
        // a capability no caller has asked for.
        {
            let (view_proj, view_rows) = (camera.to_col_major_array(), camera.view_rows());
            let (sway, air, air_volume) = (self.sway, self.air, self.air_volume.at);
            self.device.frame_gate().write_with(
                &self.camera_buffer,
                "write the camera uniform buffer",
                move |held| {
                    held.view_proj = view_proj;
                    held.view_rows = view_rows;
                    held.sway = sway;
                    held.air = air;
                    held.air_volume = air_volume;
                },
            )?;
        }

        // The palettes' buffer, written when the parts were posed. Every draw
        // binds the SAME set 1 and reads its own window out of it.
        let rows = palette::shared_rows(draws.iter().map(|draw| draw.palette))?;
        if let Some(rows) = rows.filter(|rows| **rows != self.palette_buffer) {
            self.palette_buffer = rows.clone();
            self.rebuild_set_one()?;
        }
        Ok(draws
            .iter()
            .map(|draw| {
                draw.palette
                    .map_or(palette::NO_PALETTE, |window| window.pal)
            })
            .collect())
    }
}

/// A full-target viewport, in the same shape [`crate::offscreen`] uses.
fn viewport(extent: [u32; 2]) -> Result<Viewport, RenderError> {
    let side = |value: u32| {
        u16::try_from(value)
            .map(f32::from)
            .map_err(|_| RenderError::Vulkan {
                context: "narrow the viewport extent",
                source: format!("extent {value} exceeds any supported viewport dimension").into(),
            })
    };
    Ok(Viewport {
        offset: [0.0, 0.0],
        extent: [side(extent[0])?, side(extent[1])?],
        depth_range: 0.0..=1.0,
    })
}
