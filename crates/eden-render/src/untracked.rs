//! **Draws recorded without vulkano's automatic tracking**: a secondary command
//! buffer recorded with vulkano's raw
//! `RecordingCommandBuffer`, which a tracked primary executes inside a render
//! pass begun for secondary contents.
//!
//! Why (map 387578): every
//! draw the prop program (since retired) recorded was its own
//! `draw_indexed` with a 32-binding set, and vulkano's `AutoCommandBufferBuilder`
//! tracks every binding of every draw and resolves it again in `build()`:
//! 1283 such draws cost `build()` ~220 ms of a ~300 ms frame (GPU ~6 ms).
//! Recorded here they cost a few microseconds each. The translated `DX9S`
//! draws (`dx9s::draw`, three sets and a push block each) followed (map
//! 291861's cave: 3083 draws,
//! `build()` ~150 ms of a 184 ms record) — [`Recorder::draw_sets`]. The
//! bindless pass's indirect runs after a band's first followed (an
//! outpost crowd: ~40 runs by material, ~45 us of `build()` each) —
//! [`Recorder::draw_indirect`].
//!
//! The invariants, as this module holds them:
//!
//! - **I1** every object a command names outlives the GPU's use:
//!   [`UntrackedSecondary`] keeps an `Arc` of each, and the primary keeps the
//!   secondary until its own fence (vulkano's `execute_commands` stores it).
//! - **I2** no host write to a buffer an in-flight command reads: the offscreen
//!   target waits every frame (`OffscreenTarget::finish`); the window keeps
//!   one frame in flight and every host write that can come before
//!   the next render's wait first waits the device's
//!   [`FrameGate`](crate::frame_gate::FrameGate) (`frame_gate.rs` lists them).
//! - **I3** no layout change here: nothing but binds and draws is recorded,
//!   and the sampled images rest in `ShaderReadOnlyOptimal` (vulkano's
//!   default for a `SAMPLED | TRANSFER_DST` image, the layout a descriptor
//!   names), uploaded by their own submissions (a queued atlas: the queue's
//!   submission, which the frame's waits for on a semaphore,
//!   `MeshPass::submit_queued`).
//! - **I4** no write -> read hazard with a tracked command of the same frame:
//!   the draws read load-time images, host-written buffers, the attachments
//!   of the pass they are executed in, and the sun shadow's cascade array
//!   (written by this frame's tracked caster passes) — which the
//!   run's first draw, recorded TRACKED just before the secondary
//!   (`mesh::bindless`), makes vulkano transition and barrier first; a
//!   barrier covers every later command. Assumed: a run whose first draw is
//!   skipped (its pipeline still building) reads the copy unsynchronised. A
//!   translated splice reads the sun shadow's map, contact and transmittance in
//!   set 1, which `dx9s.vert` alone declares and so every translated pipeline
//!   names alike: its first draw, recorded tracked
//!   (`Dx9sPass::record_untracked`; a translated draw exists only once its
//!   pipeline is built), carries that barrier. The froxel fog's volume (set 1
//!   of the scenery and the translated draws, written by the frame's compute
//!   before the world pass) has its barrier from the fog's own apply
//!   (`FogPass::draw`), recorded tracked in the same pass over the same volume:
//!   vulkano puts it before the pass. The UI's meshes sample textures uploaded
//!   or rendered in the same frame: `UiPass::record_in` samples each by a
//!   tracked draw first.
//!
//! **The safe API.** Every `unsafe` block of the untracked path
//! is in this module, each with a SAFETY comment naming the invariant it
//! rests on; callers record through [`Recorder`]'s safe methods only:
//! - I1 by construction: every method keeps an `Arc` of each object it binds
//!   or draws from (`Recorder::hold`), and [`UntrackedSecondary`] owns them.
//! - I2 by construction: [`Recorder`] begins only after the device's frame
//!   gate was waited ([`Waited`](crate::frame_gate::Waited), taken in
//!   `Recorder::begin`), so no frame that could read what it names is in
//!   flight while it records; the writes that precede a render wait the gate
//!   themselves (`frame_gate.rs`).
//! - I3 by omission: the API exposes binds, push constants, dynamic viewport
//!   and depth bias, and draws only; nothing that changes an image layout.
//! - I4 stays the callers' (which resources a frame writes before it reads
//!   them), as each caller's docs state.

use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vulkano::{
    VulkanObject,
    buffer::{BufferContents, IndexBuffer, Subbuffer},
    command_buffer::{
        CommandBuffer, CommandBufferBeginInfo, CommandBufferInheritanceInfo, CommandBufferLevel,
        CommandBufferUsage, DrawIndexedIndirectCommand, RecordingCommandBuffer,
        SecondaryCommandBufferAbstract, SecondaryCommandBufferResourcesUsage,
    },
    descriptor_set::DescriptorSet,
    device::{Device, DeviceOwned},
    pipeline::{
        GraphicsPipeline, PipelineBindPoint, PipelineLayout,
        graphics::viewport::{Scissor, Viewport},
    },
    render_pass::Subpass,
};

use crate::{device::RenderDevice, error::RenderError};

/// One indexed draw with its sets bound from 0 and a push block: a
/// translated (`dx9s::draw`) draw.
pub(crate) struct SetsDraw<'d, Pc> {
    pub(crate) pipeline: &'d Arc<GraphicsPipeline>,
    pub(crate) layout: &'d Arc<PipelineLayout>,
    pub(crate) sets: &'d [Arc<DescriptorSet>],
    pub(crate) vertices: &'d Subbuffer<[u8]>,
    pub(crate) indices: &'d Subbuffer<[u16]>,
    pub(crate) index_count: u32,
    pub(crate) push: &'d Pc,
}

/// [`SetsDraw`] with its sets from `first_set`, in a viewport of its own: an
/// agent silhouette part in its atlas tile (`agent_shadow`).
pub(crate) struct TileDraw<'d, Pc> {
    pub(crate) sets: SetsDraw<'d, Pc>,
    pub(crate) first_set: u32,
    pub(crate) viewport: Viewport,
}

/// One non-indexed draw with set 0 bound and a push block: a particle run,
/// instances `first..first + count` of `instance_vertices` vertices each
/// (a record per sprite).
pub(crate) struct VerticesDraw<'d, Pc> {
    pub(crate) pipeline: &'d Arc<GraphicsPipeline>,
    pub(crate) layout: &'d Arc<PipelineLayout>,
    pub(crate) set: &'d Arc<DescriptorSet>,
    pub(crate) vertices: &'d Subbuffer<[u8]>,
    pub(crate) first: u32,
    pub(crate) count: u32,
    pub(crate) instance_vertices: u32,
    pub(crate) push: &'d Pc,
}

/// One UI mesh (`crate::ui`): set 0 and a push block, its scissor, and its
/// indices in the frame's index buffer, which count from `vertex_offset`
/// ([`Recorder::bind_ui_meshes`]).
pub(crate) struct UiDraw<'d, Pc> {
    pub(crate) pipeline: &'d Arc<GraphicsPipeline>,
    pub(crate) layout: &'d Arc<PipelineLayout>,
    pub(crate) set: &'d Arc<DescriptorSet>,
    /// The same for every draw of one pipeline.
    pub(crate) push: &'d Pc,
    pub(crate) scissor: Scissor,
    pub(crate) first_index: u32,
    pub(crate) index_count: u32,
    pub(crate) vertex_offset: i32,
}

/// One bindless run (`mesh::bindless`): its sets bound from 0, a geometry
/// page, and the run's slice of the frame's indirect commands.
pub(crate) struct IndirectDraw<'d> {
    pub(crate) pipeline: &'d Arc<GraphicsPipeline>,
    pub(crate) layout: &'d Arc<PipelineLayout>,
    pub(crate) sets: &'d [Arc<DescriptorSet>],
    pub(crate) vertices: &'d Subbuffer<[u8]>,
    pub(crate) indices: &'d Subbuffer<[u16]>,
    pub(crate) commands: Subbuffer<[DrawIndexedIndirectCommand]>,
}

/// An owned [`IndirectDraw`]: nothing borrowed, so a plan can hold
/// it and hand it to whichever thread records it.
#[derive(Clone)]
pub(crate) struct OwnedIndirect {
    pub(crate) pipeline: Arc<GraphicsPipeline>,
    pub(crate) layout: Arc<PipelineLayout>,
    pub(crate) sets: Arc<[Arc<DescriptorSet>]>,
    pub(crate) vertices: Subbuffer<[u8]>,
    pub(crate) indices: Subbuffer<[u16]>,
    pub(crate) commands: Subbuffer<[DrawIndexedIndirectCommand]>,
}

impl OwnedIndirect {
    fn borrowed(&self) -> IndirectDraw<'_> {
        IndirectDraw {
            pipeline: &self.pipeline,
            layout: &self.layout,
            sets: &self.sets,
            vertices: &self.vertices,
            indices: &self.indices,
            commands: self.commands.clone(),
        }
    }
}

/// One untracked draw command the world's plan carries, owned
/// ([`Recorder::record`]).
#[derive(Clone)]
pub(crate) enum Cmd {
    Indirect(OwnedIndirect),
}

/// The vertex and index buffers a secondary's commands name (I1).
#[derive(Default)]
struct KeptMeshes {
    vertices: Vec<Subbuffer<[u8]>>,
    indices: Vec<Subbuffer<[u16]>>,
}

/// The sets one bind can name without a heap list (every pass binds at most
/// its three or four sets).
const INLINE_SETS: usize = 4;

/// A secondary being recorded for `subpass`, with the frame's viewport set.
pub(crate) struct Recorder {
    inner: RecordingCommandBuffer,
    keep: Vec<Arc<dyn Any + Send + Sync>>,
    /// The mesh buffers bound (I1), kept apart from [`Recorder::keep`] so a
    /// bind costs a push instead of a heap box.
    keep_meshes: KeptMeshes,
    pipeline: Option<Arc<GraphicsPipeline>>,
    set: Option<(Arc<DescriptorSet>, Vec<u32>)>,
    /// [`Recorder::draw_sets`]' bound sets from 0, and mesh slices (buffer,
    /// offset of each).
    sets: Vec<Arc<DescriptorSet>>,
    mesh: Option<[u64; 4]>,
    /// [`Recorder::draw_ui`]'s.
    scissor: Option<Scissor>,
    draws: usize,
}

impl Recorder {
    /// Begins a one-time secondary inheriting `subpass`; dynamic state is not
    /// inherited, so the viewport is set here.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the buffer cannot be allocated or begun.
    pub(crate) fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        viewport: Viewport,
    ) -> Result<Self, RenderError> {
        let waited = device.frame_gate().waited()?;
        Self::begin(
            waited,
            device,
            subpass,
            viewport,
            CommandBufferUsage::OneTimeSubmit,
        )
    }

    /// [`Recorder::new`] (or, `reusable`, one a later frame may
    /// execute again, [`Reuse`]: multiple submit) under a gate wait the caller already made: what a recording thread
    /// that must not touch the gate itself takes.
    ///
    /// # Errors
    ///
    /// As [`Recorder::new`].
    pub(crate) fn with_waited(
        waited: crate::frame_gate::Waited,
        device: &RenderDevice,
        subpass: &Subpass,
        viewport: Viewport,
        reusable: bool,
    ) -> Result<Self, RenderError> {
        // Simultaneous use: a kept secondary is executed by frame
        // N+1's primary (recorded at its `build()`, before the gate) while
        // frame N's primary that executed it may still be pending.
        let usage = if reusable {
            CommandBufferUsage::SimultaneousUse
        } else {
            CommandBufferUsage::OneTimeSubmit
        };
        Self::begin(waited, device, subpass, viewport, usage)
    }

    /// `_waited`, I2: no earlier frame is in flight from here on.
    fn begin(
        _waited: crate::frame_gate::Waited,
        device: &RenderDevice,
        subpass: &Subpass,
        viewport: Viewport,
        usage: CommandBufferUsage,
    ) -> Result<Self, RenderError> {
        let mut inner = RecordingCommandBuffer::new(
            device.command_buffer_allocator(),
            device.queue().queue_family_index(),
            CommandBufferLevel::Secondary,
            CommandBufferBeginInfo {
                usage,
                inheritance_info: Some(CommandBufferInheritanceInfo {
                    render_pass: Some(subpass.clone().into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("begin an untracked secondary"))?;
        // SAFETY: a dynamic-state set naming no resource (I1-I4 do not
        // apply); vulkano validates its arguments per call.
        unsafe { inner.set_viewport(0, &[viewport]) }
            .map_err(RenderError::vulkan("set the untracked viewport"))?;
        Ok(Self {
            inner,
            keep: Vec::new(),
            keep_meshes: KeptMeshes::default(),
            pipeline: None,
            set: None,
            sets: Vec::new(),
            mesh: None,
            scissor: None,
            draws: 0,
        })
    }

    /// The dynamic depth bias (a shadow cascade's, which the
    /// primary sets for its inline twin; dynamic state is not inherited).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] when vulkano's per-call validation refuses it.
    pub(crate) fn set_depth_bias(
        &mut self,
        constant: f32,
        clamp: f32,
        slope: f32,
    ) -> Result<(), RenderError> {
        // SAFETY: a dynamic-state set naming no resource (I1-I4 do not
        // apply); vulkano validates its arguments per call.
        unsafe { self.inner.set_depth_bias(constant, clamp, slope) }
            .map_err(RenderError::vulkan("set the untracked depth bias"))?;
        Ok(())
    }

    /// How many draws were recorded.
    pub(crate) const fn draws(&self) -> usize {
        self.draws
    }

    /// Records one draw that binds several sets and a push block, binding
    /// only the pipeline, the sets from the first that changed, and the mesh
    /// that changed since the last.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] when a command's own arguments fail vulkano's
    /// per-call validation.
    pub(crate) fn draw_sets<Pc: BufferContents>(
        &mut self,
        draw: &SetsDraw<'_, Pc>,
    ) -> Result<(), RenderError> {
        self.draw_sets_instanced(draw, (1, 0))
    }

    /// [`Recorder::draw_sets`] over `instances` instances from
    /// `first_instance` (a rigid run, its placements' light
    /// matrices in the instance buffer one of `draw.sets` names).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] when a command's own arguments fail vulkano's
    /// per-call validation.
    pub(crate) fn draw_sets_instanced<Pc: BufferContents>(
        &mut self,
        draw: &SetsDraw<'_, Pc>,
        (instances, first_instance): (u32, u32),
    ) -> Result<(), RenderError> {
        let &SetsDraw {
            pipeline,
            layout,
            sets,
            vertices,
            indices,
            index_count,
            push,
        } = draw;
        self.bind_sets_and_mesh(pipeline, layout, sets, (vertices, indices), 0)?;
        // SAFETY: a plain value block naming no resource (I1-I4 do not
        // apply), validated against `layout`'s ranges.
        unsafe { self.inner.push_constants(layout, 0, push) }
            .map_err(RenderError::vulkan("set untracked push constants"))?;
        // SAFETY: the caller's draw addresses only its own mesh's indices,
        // validated against its vertex count at upload (`dx9s::draw`'s SAFETY
        // argument for its tracked twin holds unchanged); instances
        // `first_instance..first_instance + instances` are rows the caller
        // wrote, for this draw, into the buffer its set names (one instance
        // from 0 for every caller but the rigid runs: `shadow::transmit`'s
        // `upload_instances` argument, as for its tracked twin).
        unsafe {
            self.inner
                .draw_indexed(index_count, instances, 0, 0, first_instance)
        }
        .map_err(RenderError::vulkan("record an untracked draw"))?;
        self.draws = self.draws.saturating_add(1);
        Ok(())
    }

    /// One agent silhouette part: its tile's viewport, its palette set at
    /// `first_set`, a push block and its mesh.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] when a command's own arguments fail vulkano's
    /// per-call validation.
    pub(crate) fn draw_tile<Pc: BufferContents>(
        &mut self,
        draw: &TileDraw<'_, Pc>,
    ) -> Result<(), RenderError> {
        let TileDraw {
            sets,
            first_set,
            viewport,
        } = draw;
        // SAFETY: a dynamic-state set naming no resource (I1-I4 do not
        // apply); vulkano validates its arguments per call.
        unsafe { self.inner.set_viewport(0, std::slice::from_ref(viewport)) }
            .map_err(RenderError::vulkan("set an untracked tile"))?;
        self.bind_sets_and_mesh(
            sets.pipeline,
            sets.layout,
            sets.sets,
            (sets.vertices, sets.indices),
            *first_set,
        )?;
        // SAFETY: a plain value block naming no resource (I1-I4 do not
        // apply), validated against `layout`'s ranges.
        unsafe { self.inner.push_constants(sets.layout, 0, sets.push) }
            .map_err(RenderError::vulkan("set untracked push constants"))?;
        // SAFETY: the part's index count describes the index slice it came
        // with, whose indices address the vertex slice beside it; the palette
        // read is clamped to its window's group count (the tracked twin's
        // argument, `agent_shadow`).
        unsafe { self.inner.draw_indexed(sets.index_count, 1, 0, 0, 0) }
            .map_err(RenderError::vulkan("record an untracked tile"))?;
        self.draws = self.draws.saturating_add(1);
        Ok(())
    }

    /// Records one bindless run: its indirect commands over its page, binding
    /// only the pipeline, the sets from the first that changed, and the page
    /// that changed since the last.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] when a command's own arguments fail vulkano's
    /// per-call validation.
    pub(crate) fn draw_indirect(&mut self, draw: IndirectDraw<'_>) -> Result<(), RenderError> {
        let IndirectDraw {
            pipeline,
            layout,
            sets,
            vertices,
            indices,
            commands,
        } = draw;
        self.bind_sets_and_mesh(pipeline, layout, sets, (vertices, indices), 0)?;
        let count = u32::try_from(commands.len()).unwrap_or(u32::MAX);
        let stride = u32::try_from(size_of::<DrawIndexedIndirectCommand>()).unwrap_or(u32::MAX);
        // SAFETY: each command was packed from its draw's own mesh in the
        // bound page and addresses only that mesh's indices and its own
        // per-draw record (`mesh::bindless`'s SAFETY argument for its tracked
        // twin holds unchanged); the buffer is host written before submission
        // (I2, I4) and kept alive below (I1).
        unsafe { self.inner.draw_indexed_indirect(&commands, count, stride) }
            .map_err(RenderError::vulkan("record an untracked indirect draw"))?;
        self.hold(Arc::new(commands));
        self.draws = self.draws.saturating_add(1);
        Ok(())
    }

    /// Binds `pipeline`, `sets` from the first that changed and the mesh
    /// `(vertices, indices)`, each only when it changed since the last draw.
    fn bind_sets_and_mesh(
        &mut self,
        pipeline: &Arc<GraphicsPipeline>,
        layout: &Arc<PipelineLayout>,
        sets: &[Arc<DescriptorSet>],
        (vertices, indices): (&Subbuffer<[u8]>, &Subbuffer<[u16]>),
        first_set: u32,
    ) -> Result<(), RenderError> {
        if self
            .pipeline
            .as_ref()
            .is_none_or(|bound| !Arc::ptr_eq(bound, pipeline))
        {
            // SAFETY: I1 (held just below); built for a subpass compatible
            // with the inherited one, as `draw_indexed`'s pipeline.
            unsafe { self.inner.bind_pipeline_graphics(pipeline) }
                .map_err(RenderError::vulkan("bind an untracked pipeline"))?;
            self.hold(Arc::clone(pipeline));
            self.hold(Arc::clone(layout));
            self.pipeline = Some(Arc::clone(pipeline));
            self.set = None;
            self.sets.clear();
        }
        let first = sets
            .iter()
            .zip(&self.sets)
            .take_while(|(set, bound)| Arc::ptr_eq(set, bound))
            .count();
        if let Some(changed) = sets.get(first..).filter(|changed| !changed.is_empty())
            && let Some(head) = changed.first()
        {
            // On the stack when it fits: a draw's sets are bound per draw.
            let mut inline = [head.as_raw(); INLINE_SETS];
            let spilled: Vec<_>;
            let raw = if changed.len() <= INLINE_SETS {
                for (slot, set) in inline.iter_mut().zip(changed) {
                    *slot = set.as_raw();
                }
                inline.get(..changed.len()).unwrap_or(&[])
            } else {
                spilled = changed.iter().map(|set| set.as_raw()).collect();
                spilled.as_slice()
            };
            // SAFETY: each set was built against `layout`'s set of its index
            // with every binding the stages declare written (the caller's
            // contract); images, buffers and lifetimes as `draw_indexed`'s set.
            unsafe {
                self.inner.bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    layout,
                    first_set.saturating_add(u32::try_from(first).unwrap_or(u32::MAX)),
                    raw,
                    &[],
                )
            }
            .map_err(RenderError::vulkan("bind untracked sets"))?;
            for set in changed {
                self.hold(Arc::clone(set));
            }
            self.sets.truncate(first);
            self.sets.extend(changed.iter().cloned());
            self.set = None;
        }
        let mesh = [
            Arc::as_ptr(vertices.buffer()) as u64,
            vertices.offset(),
            Arc::as_ptr(indices.buffer()) as u64,
            indices.offset(),
        ];
        if self.mesh != Some(mesh) {
            // SAFETY: I1 (held below), I2 (the gate was waited at begin),
            // I4 (host-written before submission), as `draw_indexed`'s.
            unsafe {
                self.inner
                    .bind_vertex_buffers(0, std::slice::from_ref(vertices))
            }
            .map_err(RenderError::vulkan("bind untracked vertex buffers"))?;
            let index = IndexBuffer::U16(indices.clone());
            // SAFETY: as the vertex buffers (I1, I2, I4).
            unsafe { self.inner.bind_index_buffer(&index) }
                .map_err(RenderError::vulkan("bind an untracked index buffer"))?;
            self.keep_meshes.vertices.push(vertices.clone());
            self.keep_meshes.indices.push(indices.clone());
            self.mesh = Some(mesh);
        }
        Ok(())
    }

    /// Records one non-indexed draw of `count` vertices from `first` in
    /// `vertices`, with `set` bound at 0 and a push block: a particle run
    /// (`scene::particles`). Binds only the pipeline, set and buffer that
    /// changed since the last.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] when a command's own arguments fail vulkano's
    /// per-call validation.
    pub(crate) fn draw_vertices<Pc: BufferContents>(
        &mut self,
        draw: &VerticesDraw<'_, Pc>,
    ) -> Result<(), RenderError> {
        let &VerticesDraw {
            pipeline,
            layout,
            set,
            vertices,
            first,
            count,
            instance_vertices,
            push,
        } = draw;
        self.bind_one_set(pipeline, layout, set)?;
        let mesh = [
            Arc::as_ptr(vertices.buffer()) as u64,
            vertices.offset(),
            0,
            0,
        ];
        if self.mesh != Some(mesh) {
            // SAFETY: a host-written buffer (I2, I4), kept alive below (I1).
            unsafe {
                self.inner
                    .bind_vertex_buffers(0, std::slice::from_ref(vertices))
            }
            .map_err(RenderError::vulkan("bind untracked vertex buffers"))?;
            self.keep_meshes.vertices.push(vertices.clone());
            self.mesh = Some(mesh);
        }
        // SAFETY: a plain value block naming no resource (I1-I4 do not
        // apply), validated against `layout`'s ranges.
        unsafe { self.inner.push_constants(layout, 0, push) }
            .map_err(RenderError::vulkan("set untracked push constants"))?;
        // SAFETY: instances `first..first + count` were written to the bound
        // buffer for this draw (the tracked twin's SAFETY argument,
        // `scene::particles`, holds unchanged).
        unsafe { self.inner.draw(instance_vertices, count, 0, first) }
            .map_err(RenderError::vulkan("record an untracked draw"))?;
        self.draws = self.draws.saturating_add(1);
        Ok(())
    }

    /// Binds `pipeline` and `set` at 0, each only when it changed since the last
    /// draw; whether the pipeline did.
    fn bind_one_set(
        &mut self,
        pipeline: &Arc<GraphicsPipeline>,
        layout: &Arc<PipelineLayout>,
        set: &Arc<DescriptorSet>,
    ) -> Result<bool, RenderError> {
        let changed = self
            .pipeline
            .as_ref()
            .is_none_or(|bound| !Arc::ptr_eq(bound, pipeline));
        if changed {
            // SAFETY: I1 (held just below); built for a subpass compatible
            // with the inherited one, as `draw_indexed`'s pipeline.
            unsafe { self.inner.bind_pipeline_graphics(pipeline) }
                .map_err(RenderError::vulkan("bind an untracked pipeline"))?;
            self.hold(Arc::clone(pipeline));
            self.hold(Arc::clone(layout));
            self.pipeline = Some(Arc::clone(pipeline));
            self.set = None;
            self.sets.clear();
        }
        if self.sets.len() != 1
            || self
                .sets
                .first()
                .is_none_or(|bound| !Arc::ptr_eq(bound, set))
        {
            // SAFETY: the set was built against `layout`'s set 0 with every
            // binding the stages declare written (the caller's contract);
            // its images are textures resting in the layout it names: load-time
            // ones (I3), or a UI one that a tracked draw used first if this
            // frame wrote it (I4, `ui::UiPass::record_in`); its camera buffer
            // is host written before submission (I2, I4), and it is kept
            // alive (I1).
            unsafe {
                self.inner.bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    layout,
                    0,
                    &[set.as_raw()],
                    &[],
                )
            }
            .map_err(RenderError::vulkan("bind an untracked set"))?;
            self.hold(Arc::clone(set));
            self.sets.clear();
            self.sets.push(Arc::clone(set));
            self.set = None;
        }
        Ok(changed)
    }

    /// Binds the frame's UI vertices and indices, for every [`Recorder::draw_ui`]
    /// after it.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] when vulkano's per-call validation refuses it.
    pub(crate) fn bind_ui_meshes(
        &mut self,
        vertices: &Subbuffer<[u8]>,
        indices: &Subbuffer<[u32]>,
    ) -> Result<(), RenderError> {
        // SAFETY: a slice of an arena no earlier frame reads, host written
        // before submission (I2, I4), kept alive below (I1).
        unsafe {
            self.inner
                .bind_vertex_buffers(0, std::slice::from_ref(vertices))
        }
        .map_err(RenderError::vulkan("bind untracked vertex buffers"))?;
        // SAFETY: as the vertices (I1, I2, I4).
        unsafe {
            self.inner
                .bind_index_buffer(&IndexBuffer::U32(indices.clone()))
        }
        .map_err(RenderError::vulkan("bind an untracked index buffer"))?;
        self.keep_meshes.vertices.push(vertices.clone());
        self.hold(Arc::new(indices.clone()));
        self.mesh = None;
        Ok(())
    }

    /// Records one UI mesh of [`Recorder::bind_ui_meshes`]' buffers, setting only
    /// the pipeline with its push block, the set and the scissor that changed.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] when a command's own arguments fail vulkano's
    /// per-call validation.
    pub(crate) fn draw_ui<Pc: BufferContents>(
        &mut self,
        draw: &UiDraw<'_, Pc>,
    ) -> Result<(), RenderError> {
        if self.bind_one_set(draw.pipeline, draw.layout, draw.set)? {
            // SAFETY: a plain value block naming no resource (I1-I4 do not
            // apply), validated against `layout`'s ranges.
            unsafe { self.inner.push_constants(draw.layout, 0, draw.push) }
                .map_err(RenderError::vulkan("set untracked push constants"))?;
        }
        if self.scissor != Some(draw.scissor) {
            // SAFETY: a dynamic-state set naming no resource (I1-I4 do not
            // apply); vulkano validates its arguments per call.
            unsafe { self.inner.set_scissor(0, &[draw.scissor]) }
                .map_err(RenderError::vulkan("set an untracked scissor"))?;
            self.scissor = Some(draw.scissor);
        }
        // SAFETY: the caller's range lies in the bound index buffer and its
        // indices plus the offset address its own mesh's vertices
        // (`ui::UiPass::pack`'s argument, as for the tracked twin).
        unsafe {
            self.inner
                .draw_indexed(draw.index_count, 1, draw.first_index, draw.vertex_offset, 0)
        }
        .map_err(RenderError::vulkan("record an untracked UI draw"))?;
        self.draws = self.draws.saturating_add(1);
        Ok(())
    }

    /// Records one owned command: what the borrowed call for its
    /// kind records.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] when a command's own arguments fail vulkano's
    /// per-call validation.
    pub(crate) fn record(&mut self, cmd: &Cmd) -> Result<(), RenderError> {
        match cmd {
            Cmd::Indirect(draw) => self.draw_indirect(draw.borrowed()),
        }
    }

    /// Keeps `object` alive with the secondary (I1).
    fn hold<T: Any + Send + Sync>(&mut self, object: Arc<T>) {
        self.keep.push(object);
    }

    /// Ends the recording.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the buffer cannot be ended.
    pub(crate) fn finish(self) -> Result<Arc<UntrackedSecondary>, RenderError> {
        // SAFETY: every command recorded above was a bind or a draw inside the
        // inherited render pass; nothing is left open.
        let inner = unsafe { self.inner.end() }
            .map_err(RenderError::vulkan("end an untracked secondary"))?;
        let inheritance = inner
            .inheritance_info()
            .cloned()
            .ok_or(RenderError::Vulkan {
                context: "end an untracked secondary",
                source: "a secondary without inheritance info".into(),
            })?;
        Ok(Arc::new(UntrackedSecondary {
            inner,
            inheritance,
            _keep: self.keep,
            _keep_meshes: self.keep_meshes,
            locked: AtomicBool::new(false),
            usage: SecondaryCommandBufferResourcesUsage::default(),
        }))
    }
}

/// An ended untracked secondary. vulkano tracks nothing inside it: its
/// resource usage is empty.
pub(crate) struct UntrackedSecondary {
    inner: CommandBuffer,
    inheritance: CommandBufferInheritanceInfo,
    _keep: Vec<Arc<dyn Any + Send + Sync>>,
    _keep_meshes: KeptMeshes,
    /// One-time submit: executed once (a reusable one, [`Recorder::with_waited`]:
    /// again on a later frame).
    locked: AtomicBool,
    usage: SecondaryCommandBufferResourcesUsage,
}

impl std::fmt::Debug for UntrackedSecondary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UntrackedSecondary").finish_non_exhaustive()
    }
}

// SAFETY: the handle is the ended command buffer's own.
unsafe impl VulkanObject for UntrackedSecondary {
    type Handle = <CommandBuffer as VulkanObject>::Handle;

    fn handle(&self) -> Self::Handle {
        self.inner.handle()
    }
}

// SAFETY: the device is the ended command buffer's own.
unsafe impl DeviceOwned for UntrackedSecondary {
    fn device(&self) -> &Arc<Device> {
        self.inner.device()
    }
}

// SAFETY: I1-I4 in the module docs: everything the commands name is kept
// alive here, and no use needs vulkano's synchronization.
unsafe impl SecondaryCommandBufferAbstract for UntrackedSecondary {
    fn as_raw(&self) -> &CommandBuffer {
        &self.inner
    }

    fn usage(&self) -> CommandBufferUsage {
        self.inner.usage()
    }

    fn inheritance_info(&self) -> &CommandBufferInheritanceInfo {
        &self.inheritance
    }

    fn lock_record(&self) -> Result<(), Box<vulkano::ValidationError>> {
        // A reusable one ([`Reuse`]) is recorded with simultaneous use: the
        // next frame's primary may execute it while the last one's is pending.
        if self.inner.usage() == CommandBufferUsage::OneTimeSubmit
            && self.locked.swap(true, Ordering::SeqCst)
        {
            return Err(Box::new(vulkano::ValidationError {
                problem: "an untracked secondary is one-time submit and was already executed"
                    .into(),
                ..Default::default()
            }));
        }
        Ok(())
    }

    unsafe fn unlock(&self) {}

    fn resources_usage(&self) -> &SecondaryCommandBufferResourcesUsage {
        &self.usage
    }
}

/// **Persistent draw lists**. The world pass's untracked
/// secondaries (a prop program run, a band's indirect runs) kept from the
/// last frame by the key of everything they name ([`Key`]): a run whose key is
/// unchanged executes the kept secondary instead of being recorded again. What
/// its draws read per frame (the batch ring, the instance rows, the indirect
/// commands) is host-written before submission at the same offsets (I2, I4),
/// so the same commands draw this frame's values.
#[derive(Debug, Default)]
pub(crate) struct Reuse {
    last: Vec<(Vec<u64>, Arc<UntrackedSecondary>)>,
    now: Vec<(Vec<u64>, Arc<UntrackedSecondary>)>,
    /// This frame's runs executed from the last frame's lists.
    pub(crate) hits: usize,
    /// This frame's runs recorded.
    pub(crate) misses: usize,
}

impl Reuse {
    /// A new frame: what the last one did not use is dropped.
    pub(crate) fn begin_frame(&mut self) {
        self.last = std::mem::take(&mut self.now);
        self.hits = 0;
        self.misses = 0;
    }

    /// The last frame's secondary for `key`; it is kept for the next frame.
    /// The last frame's primary may still be pending with it: it was recorded
    /// with simultaneous use ([`Recorder::with_waited`]), and what its draws
    /// read is host-written only after that frame finished (I2).
    pub(crate) fn take(&mut self, key: &Key) -> Option<Arc<UntrackedSecondary>> {
        let at = self.last.iter().position(|(held, _)| *held == key.0)?;
        let entry = self.last.swap_remove(at);
        let secondary = Arc::clone(&entry.1);
        self.now.push(entry);
        self.hits = self.hits.saturating_add(1);
        Some(secondary)
    }

    /// Keeps `secondary`, just recorded for `key`, for the next frame.
    pub(crate) fn keep(&mut self, key: Key, secondary: &Arc<UntrackedSecondary>) {
        self.now.push((key.0, Arc::clone(secondary)));
        self.misses = self.misses.saturating_add(1);
    }
}

/// A kept run's key: every argument its commands take ([`Recorder::begin`]'s
/// inheritance and viewport, each member's binds and draw), as raw handles and
/// words, each member tagged by kind and each list length-prefixed. A handle
/// stays unique while the kept secondary holds its object (I1), sets are never
/// written after creation and pipelines are immutable, so equal keys mean
/// equal commands; everything else a draw reads is buffer contents, read at
/// execution.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Key(Vec<u64>);

/// [`Key`]'s tag word before an [`IndirectDraw`] member.
const KEY_INDIRECT: u64 = 2;

impl Key {
    /// A key for a secondary inheriting `subpass` with `viewport` set.
    pub(crate) fn new(subpass: &Subpass, viewport: &Viewport) -> Self {
        let mut key = Self(Vec::new());
        key.handle(subpass.render_pass().as_ref());
        key.0.push(u64::from(subpass.index()));
        key.0.extend(
            viewport
                .offset
                .iter()
                .chain(&viewport.extent)
                .chain([viewport.depth_range.start(), viewport.depth_range.end()])
                .map(|v| u64::from(v.to_bits())),
        );
        key
    }

    fn handle<T: VulkanObject>(&mut self, object: &T) {
        use vulkano::Handle;
        self.0.push(object.handle().as_raw());
    }

    fn word(&mut self, value: usize) {
        self.0.push(u64::try_from(value).unwrap_or(u64::MAX));
    }

    fn buffer<T: ?Sized>(&mut self, buffer: &Subbuffer<T>) {
        self.handle(buffer.buffer().as_ref());
        self.0.push(buffer.offset());
        self.0.push(buffer.size());
    }

    /// Adds one [`IndirectDraw`].
    pub(crate) fn indirect(&mut self, draw: &IndirectDraw<'_>) {
        self.0.push(KEY_INDIRECT);
        self.handle(draw.pipeline.as_ref());
        self.handle(draw.layout.as_ref());
        self.word(draw.sets.len());
        for set in draw.sets {
            self.handle(set.as_raw());
        }
        self.buffer(draw.vertices);
        self.buffer(draw.indices);
        self.buffer(&draw.commands);
    }

    /// Adds one owned command.
    pub(crate) fn cmd(&mut self, cmd: &Cmd) {
        match cmd {
            Cmd::Indirect(draw) => self.indirect(&draw.borrowed()),
        }
    }
}

/// A pass with no OIT pair as a [`crate::oit::OitPhase`] that only executes
/// untracked secondaries: a run ends the pass, executes in its LOAD twin
/// (`framebuffer`, the same attachments) begun for secondary contents, and
/// resumes in the twin. The water reflection's (first, as `ReflectPhase`) and
/// the MSAA world pass's (whose pass keeps its samples,
/// `antialias::SampleOps::Kept`). `has_pair` is `false`, so the record routes
/// no draw to a pair and the pair's calls never come.
pub(crate) struct TwinPhase {
    pub(crate) framebuffer: Arc<vulkano::render_pass::Framebuffer>,
    pub(crate) subpass: Subpass,
    /// The pass's one-sample resolve target and the scene copy
    /// ([`crate::oit::OitPhase::refresh_copy`]): the refraction splices run
    /// in the twin over it. `None` runs none (the reflection's).
    pub(crate) copy: Option<(
        Arc<vulkano::image::view::ImageView>,
        Arc<vulkano::image::view::ImageView>,
    )>,
    /// The MSAA world's resolve ([`resolve_samples`]),
    /// run before the copy reads its one-sample image; `None` at one sample.
    pub(crate) resolve: Option<SampleResolve>,
}

/// An MSAA target's resolve into its one-sample images: the empty pass
/// `pass` (its samples loaded and kept, resolved by its resolve
/// attachments; only the depth's when the colour is copied), then, when
/// the colour is resolved by a copy
/// (`antialias::resolves_colour_by_copy`), `vkCmdResolveImage` from the
/// samples into the one-sample colour.
#[derive(Debug, Clone)]
pub(crate) struct SampleResolve {
    pass: Option<Arc<vulkano::render_pass::Framebuffer>>,
    copy: Option<(
        Arc<vulkano::image::view::ImageView>,
        Arc<vulkano::image::view::ImageView>,
    )>,
}

/// The first mip and the layers of `view`, for a copy.
fn view_layers(view: &vulkano::image::view::ImageView) -> vulkano::image::ImageSubresourceLayers {
    let range = view.subresource_range();
    vulkano::image::ImageSubresourceLayers {
        aspects: range.aspects,
        mip_level: range.mip_levels.start,
        array_layers: range.array_layers.clone(),
    }
}

impl SampleResolve {
    /// The resolve of `samples` (colour, depth at N) under `pass`
    /// (`antialias::resolving_pass`, `resolve` `Some`): into `colour`, and
    /// `depth` when the pass resolves the depth.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the framebuffer cannot be created, or the
    /// pass resolves the depth and `depth` is `None`.
    pub(crate) fn new(
        pass: &Arc<vulkano::render_pass::RenderPass>,
        samples: [&Arc<vulkano::image::view::ImageView>; 2],
        colour: &Arc<vulkano::image::view::ImageView>,
        depth: Option<&Arc<vulkano::image::view::ImageView>>,
    ) -> Result<Self, RenderError> {
        let Some(subpass) = pass.subpasses().first() else {
            return Err(RenderError::Vulkan {
                context: "take the MSAA resolve subpass",
                source: "the resolve pass has no subpass".into(),
            });
        };
        let in_pass = !subpass.color_resolve_attachments.is_empty();
        let resolves_depth = subpass.depth_stencil_resolve_attachment.is_some();
        let mut attachments = Vec::new();
        if !subpass.color_attachments.is_empty() {
            attachments.push(Arc::clone(samples[0]));
        }
        attachments.push(Arc::clone(samples[1]));
        if in_pass {
            attachments.push(Arc::clone(colour));
        }
        if resolves_depth {
            attachments.push(Arc::clone(depth.ok_or(RenderError::Vulkan {
                context: "resolve the MSAA depth",
                source: "no one-sample depth was given".into(),
            })?));
        }
        let pass = if in_pass || resolves_depth {
            Some(
                vulkano::render_pass::Framebuffer::new(
                    Arc::clone(pass),
                    vulkano::render_pass::FramebufferCreateInfo {
                        attachments,
                        ..Default::default()
                    },
                )
                .map_err(RenderError::vulkan("create the MSAA resolve framebuffer"))?,
            )
        } else {
            None
        };
        let copy = (!in_pass).then(|| (Arc::clone(samples[0]), Arc::clone(colour)));
        Ok(Self { pass, copy })
    }
}

/// An MSAA target's only resolve, outside a render pass
/// ([`SampleResolve`]). The world's breaks keep their samples and resolve
/// nothing, so only the frame's end and a refraction copy pay for one.
///
/// # Errors
///
/// [`RenderError::Vulkan`] for a recording failure.
pub(crate) fn resolve_samples(
    builder: &mut vulkano::command_buffer::AutoCommandBufferBuilder<
        vulkano::command_buffer::PrimaryAutoCommandBuffer,
    >,
    resolve: Option<&SampleResolve>,
) -> Result<(), RenderError> {
    use vulkano::command_buffer::{
        RenderPassBeginInfo, ResolveImageInfo, SubpassBeginInfo, SubpassEndInfo,
    };
    let Some(resolve) = resolve else {
        return Ok(());
    };
    if let Some(pass) = resolve.pass.as_ref() {
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None; pass.attachments().len()],
                    ..RenderPassBeginInfo::framebuffer(Arc::clone(pass))
                },
                SubpassBeginInfo::default(),
            )
            .map_err(RenderError::vulkan("begin the MSAA resolve"))?
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the MSAA resolve"))?;
    }
    if let Some((samples, colour)) = resolve.copy.as_ref() {
        let region = vulkano::command_buffer::ImageResolve {
            src_subresource: view_layers(samples),
            dst_subresource: view_layers(colour),
            extent: samples.image().extent(),
            ..Default::default()
        };
        builder
            .resolve_image(ResolveImageInfo {
                regions: vec![region].into(),
                ..ResolveImageInfo::images(Arc::clone(samples.image()), Arc::clone(colour.image()))
            })
            .map_err(RenderError::vulkan("resolve the MSAA colour"))?;
    }
    Ok(())
}

/// The error of a pair call a twin phase never takes.
fn no_pair(context: &'static str) -> RenderError {
    RenderError::Vulkan {
        context,
        source: "this pass has no OIT pair".into(),
    }
}

impl crate::oit::OitPhase for TwinPhase {
    fn has_pair(&self) -> bool {
        false
    }

    fn cheap_breaks(&self) -> bool {
        self.subpass.num_samples() == Some(vulkano::image::SampleCount::Sample1)
    }

    fn subpass(&self) -> &Subpass {
        &self.subpass
    }

    fn begin(
        &mut self,
        _: &mut vulkano::command_buffer::AutoCommandBufferBuilder<
            vulkano::command_buffer::PrimaryAutoCommandBuffer,
        >,
    ) -> Result<(), RenderError> {
        Err(no_pair("begin the pair pass"))
    }

    fn composite(
        &mut self,
        _: &mut vulkano::command_buffer::AutoCommandBufferBuilder<
            vulkano::command_buffer::PrimaryAutoCommandBuffer,
        >,
    ) -> Result<(), RenderError> {
        Err(no_pair("composite the pair"))
    }

    fn copies(&self) -> bool {
        self.copy.is_some()
    }

    /// Ends the pass, resolves it ([`resolve_samples`]; at
    /// one sample the colour is the image), blits that into the scene copy,
    /// and resumes in the twin.
    fn refresh_copy(
        &mut self,
        builder: &mut vulkano::command_buffer::AutoCommandBufferBuilder<
            vulkano::command_buffer::PrimaryAutoCommandBuffer,
        >,
    ) -> Result<(), RenderError> {
        use vulkano::command_buffer::{
            BlitImageInfo, RenderPassBeginInfo, SubpassBeginInfo, SubpassContents, SubpassEndInfo,
        };
        let Some((resolved, scene_copy)) = self.copy.as_ref() else {
            return Err(no_pair("copy the scene"));
        };
        let [w, h] = self.framebuffer.extent();
        #[allow(
            clippy::cast_precision_loss,
            reason = "a framebuffer side is under 2^24, exact in f32"
        )]
        let viewport = Viewport {
            offset: [0.0, 0.0],
            extent: [w as f32, h as f32],
            depth_range: 0.0..=1.0,
        };
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the pass for the scene copy"))?;
        resolve_samples(builder, self.resolve.as_ref())?;
        builder
            .blit_image(BlitImageInfo {
                filter: vulkano::image::sampler::Filter::Linear,
                ..BlitImageInfo::images(
                    Arc::clone(resolved.image()),
                    Arc::clone(scene_copy.image()),
                )
            })
            .map_err(RenderError::vulkan(
                "copy the resolved scene for refraction",
            ))?
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None; self.framebuffer.attachments().len()],
                    ..RenderPassBeginInfo::framebuffer(Arc::clone(&self.framebuffer))
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("resume the pass in its twin"))?
            .set_viewport(0, [viewport].into_iter().collect())
            .map_err(RenderError::vulkan("set the resumed twin viewport"))?;
        Ok(())
    }

    fn untracked_subpass(&self) -> &Subpass {
        &self.subpass
    }

    fn execute_untracked(
        &mut self,
        builder: &mut vulkano::command_buffer::AutoCommandBufferBuilder<
            vulkano::command_buffer::PrimaryAutoCommandBuffer,
        >,
        secondary: Arc<UntrackedSecondary>,
    ) -> Result<(), RenderError> {
        use vulkano::command_buffer::{
            RenderPassBeginInfo, SubpassBeginInfo, SubpassContents, SubpassEndInfo,
        };
        let begin = |contents| {
            (
                RenderPassBeginInfo {
                    clear_values: vec![None; self.framebuffer.attachments().len()],
                    ..RenderPassBeginInfo::framebuffer(Arc::clone(&self.framebuffer))
                },
                SubpassBeginInfo {
                    contents,
                    ..SubpassBeginInfo::default()
                },
            )
        };
        let (pass, subpass) = begin(SubpassContents::SecondaryCommandBuffers);
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the pass for untracked draws"))?
            .begin_render_pass(pass, subpass)
            .map_err(RenderError::vulkan("begin the untracked twin pass"))?
            .execute_commands(secondary)
            .map_err(RenderError::vulkan("execute the untracked draws"))?
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the untracked twin pass"))?;
        let [w, h] = self.framebuffer.extent();
        #[allow(
            clippy::cast_precision_loss,
            reason = "a framebuffer side is under 2^24, exact in f32"
        )]
        let viewport = Viewport {
            offset: [0.0, 0.0],
            extent: [w as f32, h as f32],
            depth_range: 0.0..=1.0,
        };
        let (pass, subpass) = begin(SubpassContents::Inline);
        // The executed secondary leaves the viewport unset, and the caller's
        // next run binds a pipeline that needs it (as the OIT late pass sets
        // it on resume; without it VUID-vkCmdDrawIndexedIndirect-None-07831
        // fires under MSAA after a prop program group).
        builder
            .begin_render_pass(pass, subpass)
            .map_err(RenderError::vulkan("resume the pass in its twin"))?
            .set_viewport(0, [viewport].into_iter().collect())
            .map_err(RenderError::vulkan("set the resumed twin viewport"))?;
        Ok(())
    }
}
