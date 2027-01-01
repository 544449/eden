//! Device and queue creation, and the allocators every pass shares.
//!
//! # One queue, deliberately
//!
//! Eden asks for a single queue from a family that supports graphics (and
//! presentation, when a surface is supplied). Vulkan guarantees that a graphics
//! queue family also supports transfer, so the same queue carries uploads. A
//! separate transfer queue is a throughput optimisation with a synchronisation
//! cost, and there is nothing yet to measure it against; adding one now would
//! be speculative.
//!
//! # `khr_portability_subset`
//!
//! The extension must be enabled
//! whenever the physical device supports it -- a Vulkan spec requirement, not an
//! option. vulkano 0.35.2 does this itself inside `Device::new_unchecked`. It is
//! written out here anyway so the requirement is visible where a reader looks
//! for it, and so a future vulkano that stops doing it does not silently make
//! Eden non-conformant on macOS.
//!
//! # What is *not* enabled
//!
//! No optional feature is requested **except the bindless record's**
//! (`bindless_features`), which are the device floor: a device without them
//! is refused (`bindless_floor`), so no pass has a
//! classic fallback (there is no `supports_bindless`).

use std::sync::Arc;

use vulkano::{
    command_buffer::allocator::{
        CommandBufferAllocator, StandardCommandBufferAllocator,
        StandardCommandBufferAllocatorCreateInfo,
    },
    descriptor_set::allocator::DescriptorSetAllocator,
    device::{
        Device, DeviceCreateInfo, DeviceExtensions, DeviceFeatures, Queue, QueueCreateInfo,
        QueueFlags,
        physical::{PhysicalDevice, PhysicalDeviceType},
    },
    format::{Format, FormatFeatures},
    instance::Instance,
    memory::allocator::MemoryAllocator,
    swapchain::Surface,
};

use crate::{
    capability::CapabilityProfile,
    descriptor_sets::SetAllocator,
    device_memory::{DeviceMemoryAllocator, MemoryStats},
    error::RenderError,
    instance::physical_devices,
    mesh::{PipelineStats, registry::MeshPipelines},
};

/// Secondary command buffers the allocator reserves per pool batch: a frame
/// records one per untracked run (`crate::untracked`), a handful.
const SECONDARY_BUFFERS: usize = 16;

/// A device, its queue, its capability profile and its allocators.
///
/// Passed to every pass in this crate. Cloning is cheap -- every field is an
/// `Arc` or a small value -- and is how a pass keeps what it needs without
/// borrowing the whole renderer.
#[derive(Debug, Clone)]
pub struct RenderDevice {
    device: Arc<Device>,
    queue: Arc<Queue>,
    profile: CapabilityProfile,
    rgba8_mipmaps: bool,
    /// `textureCompressionBC` was enabled and BC1/BC2/BC3 sample linearly
    /// (`probe_bc_textures`).
    bc_textures: bool,
    /// The client's forced anisotropy level on this device (`anisotropy`).
    sampler_anisotropy: Option<f32>,
    memory: Arc<DeviceMemoryAllocator>,
    command_buffers: Arc<StandardCommandBufferAllocator>,
    descriptor_sets: Arc<SetAllocator>,
    mesh_pipelines: Arc<MeshPipelines>,
    /// The shadow passes' caster pipelines, kept across shadow
    /// maps (`crate::shadow::store`).
    shadow_pipelines: Arc<crate::shadow::store::ShadowPipelineStore>,
    /// The device's pipeline cache (`crate::pipeline_cache`): kept here, so
    /// it and the device go when the last clone drops.
    #[allow(dead_code, reason = "held for its lifetime; builds find it by device")]
    pipeline_cache: Arc<vulkano::pipeline::cache::PipelineCache>,
    /// The presented frame still on the GPU under
    /// `frames_in_flight` 2 ([`crate::frame_gate::FrameGate`]), shared by the
    /// swapchain that fills it and every pass whose host writes must wait it.
    frame_gate: Arc<crate::frame_gate::FrameGate>,
    /// The prepare workers, started on first use
    /// ([`RenderDevice::workers`]).
    workers: Arc<std::sync::OnceLock<Option<crate::render_workers::RenderWorkers>>>,
    /// What a pass binds for the froxel fog while there is none.
    no_air_volume: Arc<std::sync::OnceLock<crate::fog::volume::AirVolume>>,
    /// Inside the world pass, after a TRACKED draw read the
    /// shadow receiver's images (the terrain's head: shadow, contact,
    /// transmittance, surface, probe; `WorldLayer::record_pass`). vulkano
    /// put their barrier and layout before that pass, and nothing writes them
    /// again in it, so a later group's tracked head that reads no other
    /// GPU-written resource is redundant (`crate::untracked` I4).
    receiver_read: Arc<std::sync::atomic::AtomicBool>,
}

impl RenderDevice {
    /// Picks a physical device and creates the logical device.
    ///
    /// When `surface` is `Some`, only queue families that can present to it are
    /// considered and `khr_swapchain` is enabled; when it is `None` the device
    /// is headless and cannot be used with [`crate::swapchain`].
    ///
    /// Selection prefers a discrete GPU, then integrated, then virtual, then a
    /// software rasteriser, among the devices that meet the bindless floor; a
    /// better-ranked device below the floor does not hide one that meets it.
    /// The last row matters: a software ICD (lavapipe,
    /// `SwiftShader`) is exactly what a headless CI runner has, and the
    /// offscreen render is meant to run on it.
    ///
    /// # Errors
    ///
    /// [`RenderError::NoPhysicalDevice`] if the instance enumerated nothing,
    /// [`RenderError::NoQueueFamily`] if nothing met the requirement,
    /// [`RenderError::BelowCapabilityFloor`] if no device has the bindless
    /// features without being Mesa's Dozen (`bindless_floor`; the best-ranked
    /// device's refusal is the one reported), and
    /// [`RenderError::Vulkan`] if device creation failed.
    pub fn new(instance: &Arc<Instance>, surface: Option<&Surface>) -> Result<Self, RenderError> {
        let mut required_extensions = DeviceExtensions::empty();
        if surface.is_some() {
            required_extensions.khr_swapchain = true;
        }

        // The bindless features (`mesh::bindless`) are the floor:
        // Eden
        // refuses a device without them, and Mesa's Dozen, rather than keep
        // a classic fallback (`bindless_floor`).
        let (physical_device, queue_family_index, bindless) =
            select_physical_device(instance, surface, &required_extensions)?;

        let profile = CapabilityProfile::probe(&physical_device);
        let rgba8_mipmaps = probe_rgba8_mipmaps(&physical_device);
        let bc_textures = probe_bc_textures(&physical_device);

        // vulkano also does this, and the redundancy is the point: the
        // requirement is a spec rule about *our* device, so it is stated at our
        // call site rather than inherited from library behaviour.
        let mut enabled_extensions = required_extensions;
        if physical_device
            .supported_extensions()
            .khr_portability_subset
        {
            enabled_extensions.khr_portability_subset = true;
        }

        tracing::debug!(
            device = physical_device.properties().device_name,
            device_type = ?physical_device.properties().device_type,
            api_version = %physical_device.api_version(),
            queue_family_index,
            portability_subset = profile.is_portability_subset(),
            "selected Vulkan device"
        );

        // `samplerAnisotropy` is core-optional, outside the portability set:
        // asked, never assumed (`anisotropy` module docs).
        let sampler_anisotropy = crate::anisotropy::client_level(
            physical_device.supported_features().sampler_anisotropy,
            physical_device.properties().max_sampler_anisotropy,
        );
        let (device, mut queues) = Device::new(
            Arc::clone(&physical_device),
            DeviceCreateInfo {
                queue_create_infos: vec![QueueCreateInfo {
                    queue_family_index,
                    ..Default::default()
                }],
                enabled_extensions,
                enabled_features: DeviceFeatures {
                    sampler_anisotropy: sampler_anisotropy.is_some(),
                    // Shadow maps bind comparison samplers at descriptor update time.
                    mutable_comparison_samplers: enabled_extensions.khr_portability_subset
                        && physical_device
                            .supported_features()
                            .mutable_comparison_samplers,
                    // The OIT pair's two attachment blends (`crate::oit`):
                    // core-optional, asked, never assumed.
                    independent_blend: physical_device.supported_features().independent_blend,
                    // The sun shadow's caster clamp (`ShadowSettings::pancake`):
                    // core-optional, asked, never assumed.
                    depth_clamp: physical_device.supported_features().depth_clamp,
                    // The block-compressed world textures (`texture`
                    // module): core-optional, asked, never assumed.
                    texture_compression_bc: bc_textures,
                    // OURS: the prop program's
                    // cut-out per sample under MSAA (`mesh::pipeline`):
                    // core-optional, asked, never assumed.
                    sample_rate_shading: physical_device.supported_features().sample_rate_shading,
                    // OURS: the water that knows its depth
                    // (`crate::water::depth`), switched on while Eden runs:
                    // core-optional, asked, never assumed.
                    dual_src_blend: physical_device.supported_features().dual_src_blend,
                    ..bindless.union(&crate::capability::offered(
                        physical_device.supported_features(),
                    ))
                },
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the logical device"))?;

        let queue = queues
            .next()
            .ok_or(RenderError::NoQueueFamily("the requested queue"))?;

        let memory = Arc::new(DeviceMemoryAllocator::new(&device));
        let command_buffers = Arc::new(StandardCommandBufferAllocator::new(
            Arc::clone(&device),
            // Secondaries: `crate::untracked`'s (the default reserves none).
            StandardCommandBufferAllocatorCreateInfo {
                secondary_buffer_count: SECONDARY_BUFFERS,
                ..StandardCommandBufferAllocatorCreateInfo::default()
            },
        ));
        let descriptor_sets = Arc::new(SetAllocator::new(&device));

        let mesh_pipelines = Arc::new(MeshPipelines::new(Arc::clone(&device)));
        // Before any pipeline: every build passes this device's cache.
        let (pipeline_cache, loaded, refused) = crate::pipeline_cache::open(&device)?;
        tracing::debug!(
            loaded,
            refused = refused.as_deref(),
            "pipeline cache opened"
        );

        Ok(Self {
            device,
            queue,
            profile,
            rgba8_mipmaps,
            bc_textures,
            sampler_anisotropy,
            memory,
            command_buffers,
            descriptor_sets,
            mesh_pipelines,
            shadow_pipelines: Arc::default(),
            pipeline_cache,
            frame_gate: Arc::default(),
            workers: Arc::default(),
            no_air_volume: Arc::default(),
            receiver_read: Arc::default(),
        })
    }

    /// The frame's prepare workers; `None` on a machine with too few cores
    /// (the work runs on the calling thread).
    pub(crate) fn workers(&self) -> Option<&crate::render_workers::RenderWorkers> {
        self.workers
            .get_or_init(crate::render_workers::RenderWorkers::for_machine)
            .as_ref()
    }

    /// Whether a tracked draw has read the shadow receiver's
    /// images in the world pass being recorded (`receiver_read`'s docs).
    pub(crate) fn receiver_read(&self) -> bool {
        self.receiver_read
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Sets [`RenderDevice::receiver_read`]: on after the
    /// world pass's tracked terrain head, off at the pass's end.
    pub(crate) fn set_receiver_read(&self, on: bool) {
        self.receiver_read
            .store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// The frame in flight's gate ([`crate::frame_gate::FrameGate`]): a host
    /// write into a buffer a submitted frame may still read waits it first.
    #[must_use]
    pub fn frame_gate(&self) -> &Arc<crate::frame_gate::FrameGate> {
        &self.frame_gate
    }

    /// The device's mesh programs and pipelines, shared by every pass
    /// (`mesh::registry`).
    pub(crate) fn mesh_pipelines(&self) -> &MeshPipelines {
        &self.mesh_pipelines
    }

    /// The empty froxel volume, one for the device.
    pub(crate) fn no_air_volume(&self) -> Result<crate::fog::volume::AirVolume, RenderError> {
        if let Some(held) = self.no_air_volume.get() {
            return Ok(held.clone());
        }
        let made = crate::fog::volume::AirVolume::none(self)?;
        Ok(self.no_air_volume.get_or_init(|| made).clone())
    }

    /// Makes every record on this device build a pipeline it misses on a
    /// worker, the draw waiting, unless its pass was told otherwise (the
    /// window's device: no pipeline is built inside a frame, whichever pass
    /// asks). Off by default: a one-frame shot must draw everything.
    pub fn set_record_builds_off_thread(&self, on: bool) {
        self.mesh_pipelines.set_records_off_thread(on);
    }

    /// [`Self::mesh_pipelines`], shared, for a build worker
    /// (`MeshPipelines::ready_or_build`).
    pub(crate) fn mesh_pipelines_shared(&self) -> &Arc<MeshPipelines> {
        &self.mesh_pipelines
    }

    /// The shadow passes' caster pipelines by family, shared by
    /// every shadow map this device builds (`crate::shadow::store`).
    pub(crate) fn shadow_pipelines(&self) -> &crate::shadow::store::ShadowPipelineStore {
        &self.shadow_pipelines
    }

    /// What pipeline building has cost on this device so far: how many were
    /// built while content loaded, how many inside a record (a
    /// stall), and the time spent.
    #[must_use]
    pub fn pipeline_stats(&self) -> PipelineStats {
        self.mesh_pipelines.stats()
    }

    /// What taking and freeing the device's memory has cost so far.
    #[must_use]
    pub fn memory_stats(&self) -> MemoryStats {
        self.memory.stats()
    }

    /// The logical device.
    #[must_use]
    pub fn device(&self) -> &Arc<Device> {
        &self.device
    }

    /// The single graphics queue.
    #[must_use]
    pub fn queue(&self) -> &Arc<Queue> {
        &self.queue
    }

    /// What the selected device actually supports.
    #[must_use]
    pub fn profile(&self) -> &CapabilityProfile {
        &self.profile
    }

    /// Whether the texture module may fill a mip chain by blitting
    /// `R8G8B8A8_UNORM` down its own levels.
    ///
    /// **A format-feature question, not a portability one**, which is why it
    /// lives here beside [`RenderDevice::depth_format`] and not on
    /// [`CapabilityProfile`]: none of `BLIT_SRC`, `BLIT_DST` or
    /// `SAMPLED_IMAGE_FILTER_LINEAR` is in
    /// `VkPhysicalDevicePortabilitySubsetFeaturesKHR`'s fifteen, and
    /// mipmapping needs no capability at all — it is core Vulkan 1.0. What it
    /// needs is these three bits on this one format, and a device answers that
    /// per format.
    ///
    /// **Asked rather than assumed, and `false` degrades rather than fails.**
    /// A desktop GPU's answer says nothing about `MoltenVK`'s. A `false`
    /// gives single-level textures and one `WARN`, because refusing to draw at
    /// all would turn an image-quality gain into a hard failure on exactly the
    /// devices the capability floor exists to keep Eden running on.
    #[must_use]
    pub fn can_generate_rgba8_mipmaps(&self) -> bool {
        self.rgba8_mipmaps
    }

    /// Whether world textures may be uploaded as their own `DXTn` blocks
    /// (`BC1`/`BC2`/`BC3`) rather than expanded to `R8G8B8A8`: the device
    /// enabled `textureCompressionBC` and samples all three linearly. `false`
    /// keeps the RGBA8 path.
    #[must_use]
    pub fn supports_bc_textures(&self) -> bool {
        self.bc_textures
    }

    /// The anisotropy every world-texture sampler takes: the client's forced
    /// level (16, 8 or 4) that this device can do, or `None` (trilinear) when
    /// it lacks `samplerAnisotropy` or reaches none of them, or while "Use
    /// best texture filtering" is off. See the `anisotropy` module. A stage
    /// with texFlags 0 ([`RenderDevice::stage_sampling`]).
    #[must_use]
    pub fn sampler_anisotropy(&self) -> Option<f32> {
        self.stage_anisotropy(0)
    }

    /// The anisotropy of a stage whose material
    /// texFlags are `tex_flags` ([`RenderDevice::stage_sampling`]): the
    /// forced level while "Use best texture filtering" is on; with it off,
    /// the stage's own `0x2000` request (4, within this device's level), else
    /// none.
    #[must_use]
    pub fn stage_anisotropy(&self, tex_flags: u32) -> Option<f32> {
        self.stage_sampling(tex_flags).anisotropy
    }

    /// A world stage's sampling on this device under
    /// the current "Use best texture filtering"
    /// (`crate::anisotropy::stage_sampling`, the one rule).
    #[must_use]
    pub fn stage_sampling(&self, tex_flags: u32) -> crate::anisotropy::StageSampling {
        crate::anisotropy::stage_sampling(
            tex_flags,
            crate::anisotropy::best_filtering(),
            self.sampler_anisotropy,
        )
    }

    /// The selected device's name, as the driver reports it.
    #[must_use]
    pub fn device_name(&self) -> &str {
        &self.device.physical_device().properties().device_name
    }

    /// `[vendorID, deviceID]` — the device's identity as numbers.
    ///
    /// Beside [`RenderDevice::device_name`] and **not** a worse version of it.
    /// A harness that renders an image has to say what produced it, and it
    /// cannot ask for the name: the UI seam test (`tests/ui_seam_carries_no_text.rs`)
    /// refuses a borrowed `&str` on `compose.rs`'s surface, which is correct
    /// — that file is the seam the composition root drives, and a text
    /// accessor there is exactly the shape the rule exists to keep out.
    ///
    /// These two `u32`s carry the same information for the purpose that
    /// matters. They are what a driver bug report is keyed on, they are
    /// greppable, and they cannot carry a character name. The human-readable
    /// name is still emitted once at `DEBUG` by [`RenderDevice::new`].
    #[must_use]
    pub fn device_ids(&self) -> [u32; 2] {
        let properties = self.device.physical_device().properties();
        [properties.vendor_id, properties.device_id]
    }

    /// `maxImageDimension2D`: the largest 2D texture edge the device accepts.
    ///
    /// The number `egui::Context::set_max_texture_side` wants. Vulkan's floor
    /// is 4096 and every desktop driver reports far more, so this is not a
    /// constraint Eden's own textures will meet -- but a font atlas grows with
    /// the glyphs asked of it, and an immediate-mode UI that is never told the
    /// limit will eventually ask for one the device cannot allocate. The
    /// failure is then a texture-creation error inside a frame rather than a
    /// legible refusal.
    #[must_use]
    pub fn max_texture_side(&self) -> u32 {
        self.device
            .physical_device()
            .properties()
            .max_image_dimension2_d
    }

    /// The best **depth-only** format this device supports as a depth
    /// attachment: `D32_SFLOAT`, else `X8_D24_UNORM_PACK32`, else
    /// `D16_UNORM`.
    ///
    /// Depth-only rather than combined: a combined format drags a stencil
    /// aspect into every attachment reference, layout transition and clear
    /// value for nothing. `D24_UNORM_S8_UINT` is absent on several real
    /// drivers, which is why it is not in the list.
    ///
    /// This is a **mandatory-format** question rather than a portability one,
    /// so it lives here and not on [`crate::CapabilityProfile`]: the Vulkan
    /// specification makes `D16_UNORM` mandatory for
    /// `DEPTH_STENCIL_ATTACHMENT` with optimal tiling, and promises **at
    /// least one** of the other two without saying which.
    ///
    /// # Errors
    ///
    /// [`RenderError::NoDepthFormat`] if the device supports none of the
    /// three, which the specification does not permit.
    pub fn depth_format(&self) -> Result<Format, RenderError> {
        let physical = self.device.physical_device();
        for format in [
            Format::D32_SFLOAT,
            Format::X8_D24_UNORM_PACK32,
            Format::D16_UNORM,
        ] {
            let supported = physical.format_properties(format).is_ok_and(|properties| {
                properties
                    .optimal_tiling_features
                    .contains(FormatFeatures::DEPTH_STENCIL_ATTACHMENT)
            });
            if supported {
                tracing::debug!(
                    device = physical.properties().device_name,
                    ?format,
                    "selected depth attachment format"
                );
                return Ok(format);
            }
        }
        Err(RenderError::NoDepthFormat {
            device: physical.properties().device_name.clone(),
        })
    }

    /// The shared memory allocator.
    ///
    /// Returned already coerced to the trait object every vulkano constructor
    /// takes. Returning the concrete `Arc` instead would put an `as _` at each
    /// of the eleven call sites, which `trivial_casts` -- a workspace lint --
    /// then fires on. The unsizing happens here, at the return position, which
    /// is why these three bodies use `.clone()` rather than `Arc::clone`:
    /// `Arc::clone` infers its type parameter from the return type and so has
    /// nothing left to coerce.
    #[must_use]
    pub fn memory_allocator(&self) -> Arc<dyn MemoryAllocator> {
        self.memory.clone()
    }

    /// The same allocator, concrete: vulkano's `SubbufferAllocator` needs a
    /// sized `MemoryAllocator` and cannot take the trait object.
    pub(crate) fn sized_memory_allocator(&self) -> Arc<DeviceMemoryAllocator> {
        Arc::clone(&self.memory)
    }

    /// The shared command-buffer allocator.
    #[must_use]
    pub fn command_buffer_allocator(&self) -> Arc<dyn CommandBufferAllocator> {
        self.command_buffers.clone()
    }

    /// The shared descriptor-set allocator.
    #[must_use]
    pub fn descriptor_set_allocator(&self) -> Arc<dyn DescriptorSetAllocator> {
        self.descriptor_sets.clone()
    }

    /// This device with a descriptor-set allocator of its
    /// own, for a [`crate::scene::Scene`] and every pass it makes, and for
    /// each pass a map load makes again (terrain, sky, sun, clouds, water,
    /// the env probe).
    ///
    /// vulkano's `StandardDescriptorSetAllocator` keeps one pool entry per
    /// set layout per thread and never drops it (only `clear`, on the same
    /// thread, does). Each scene's passes make their own pipeline layouts,
    /// so every rebuilt doll scene left its pools behind on the shared
    /// allocator: the dx9s record set 2 (`texture2D[16384]`, then 32 sets a
    /// pool) a huge one each. With an allocator per scene, the scene's sets
    /// hold it, and when the last of them goes its pools go too, on every
    /// thread.
    #[must_use]
    pub fn with_own_descriptor_sets(&self) -> Self {
        let mut own = self.clone();
        own.descriptor_sets = Arc::new(SetAllocator::new(&self.device));
        own
    }

    /// Whether `other` shares this device's descriptor-set
    /// allocator (tests).
    #[must_use]
    pub fn shares_descriptor_sets(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.descriptor_sets, &other.descriptor_sets)
    }
}

/// `features` ([`bindless_features`]) as the device's
/// floor, or [`RenderError::BelowCapabilityFloor`] naming what is missing.
/// Mesa's Dozen (Vulkan on D3D12, WSL) is refused even when it offers them:
/// its NIR->DXIL compile of the dynamically indexed `texture2D[]` crashes,
/// and Eden does not render on Dozen.
#[allow(
    clippy::large_types_passed_by_value,
    reason = "the floor hands the features on"
)]
fn bindless_floor(
    device: &str,
    driver: Option<vulkano::device::physical::DriverId>,
    features: Option<DeviceFeatures>,
) -> Result<DeviceFeatures, RenderError> {
    let refuse = |missing: &str| RenderError::BelowCapabilityFloor {
        device: device.to_owned(),
        missing: missing.to_owned(),
    };
    if driver == Some(vulkano::device::physical::DriverId::MesaDozen) {
        return Err(refuse(
            "a bindless texture array Mesa's Dozen can compile (Dozen / WSL rendering is not supported)",
        ));
    }
    features.ok_or_else(|| {
        refuse(
            "the bindless features (Vulkan 1.2 descriptor indexing: runtimeDescriptorArray, \
             descriptorBindingPartiallyBound, descriptorBindingVariableDescriptorCount, \
             shaderSampledImageArrayNonUniformIndexing; multiDrawIndirect, \
             drawIndirectFirstInstance)",
        )
    })
}

/// Asks whether `R8G8B8A8_UNORM` can be both ends of a linear-filtered blit.
///
/// Split out of [`RenderDevice::new`] so the three feature bits are named in
/// one place a reader can grep. The `WARN` fires **once per device**, not once
/// per texture: one event per operation, and
/// device selection is the operation this answer belongs to.
/// The features the bindless path needs, or `None` unless the device offers
/// **all** of them ([`floor_features`]).
fn bindless_features(physical_device: &PhysicalDevice) -> Option<DeviceFeatures> {
    floor_features(
        physical_device.api_version() >= vulkano::Version::V1_2,
        physical_device.supported_features(),
    )
}

/// [`bindless_features`] over a device's Vulkan 1.2 answer and `supported`
/// features. Required (`None` without any):
///
/// * `runtime_descriptor_array`, `descriptor_binding_partially_bound`,
///   `descriptor_binding_variable_descriptor_count`,
///   `shader_sampled_image_array_non_uniform_indexing` — one unsized
///   `texture2D[]` indexed per draw;
/// * `multi_draw_indirect` — more than one command per indirect call;
/// * `draw_indirect_first_instance` — `firstInstance` carries the draw's slot in
///   the per-draw storage buffer (read as `gl_InstanceIndex`), which is what
///   avoids needing `shaderDrawParameters` at all.
///
/// The indirect pair is required: there is no runtime direct record or per-draw
/// fallback (the direct record stays as the test-only reference,
/// `MeshPass::set_direct_record`).
///
/// Descriptor indexing is core in Vulkan 1.2, so a 1.0/1.1 device answers
/// `None` here rather than through `VK_EXT_descriptor_indexing`.
fn floor_features(vulkan_1_2: bool, supported: &DeviceFeatures) -> Option<DeviceFeatures> {
    let wanted = DeviceFeatures {
        runtime_descriptor_array: true,
        descriptor_binding_partially_bound: true,
        descriptor_binding_variable_descriptor_count: true,
        shader_sampled_image_array_non_uniform_indexing: true,
        multi_draw_indirect: true,
        draw_indirect_first_instance: true,
        ..DeviceFeatures::empty()
    };
    (vulkan_1_2 && supported.contains(&wanted)).then_some(wanted)
}

/// `textureCompressionBC`, and `BC1`/`BC2`/`BC3` sampled with a linear filter
/// and copied into in optimal tiling. A device without them keeps the RGBA8
/// path (one `DEBUG`, not a `WARN`: nothing is lost but memory).
fn probe_bc_textures(physical_device: &PhysicalDevice) -> bool {
    let required = FormatFeatures::SAMPLED_IMAGE
        | FormatFeatures::SAMPLED_IMAGE_FILTER_LINEAR
        | FormatFeatures::TRANSFER_DST;
    let supported = physical_device.supported_features().texture_compression_bc
        && [
            Format::BC1_RGBA_UNORM_BLOCK,
            Format::BC2_UNORM_BLOCK,
            Format::BC3_UNORM_BLOCK,
        ]
        .into_iter()
        .all(|format| {
            physical_device
                .format_properties(format)
                .is_ok_and(|properties| properties.optimal_tiling_features.contains(required))
        });
    if !supported {
        tracing::debug!(
            device = physical_device.properties().device_name,
            "no BC1/BC2/BC3 sampling on this device; world textures upload as RGBA8"
        );
    }
    supported
}

fn probe_rgba8_mipmaps(physical_device: &PhysicalDevice) -> bool {
    let required = FormatFeatures::BLIT_SRC
        | FormatFeatures::BLIT_DST
        | FormatFeatures::SAMPLED_IMAGE_FILTER_LINEAR;

    let supported = physical_device
        .format_properties(Format::R8G8B8A8_UNORM)
        .is_ok_and(|properties| properties.optimal_tiling_features.contains(required));

    if !supported {
        tracing::warn!(
            device = physical_device.properties().device_name,
            "this device cannot blit R8G8B8A8_UNORM with a linear filter; sampled textures \
             will be single-level and distant surfaces will alias"
        );
    }

    supported
}

/// Ranks device types so the best one wins. Lower is better.
fn device_rank(kind: PhysicalDeviceType) -> u8 {
    match kind {
        PhysicalDeviceType::DiscreteGpu => 0,
        PhysicalDeviceType::IntegratedGpu => 1,
        PhysicalDeviceType::VirtualGpu => 2,
        PhysicalDeviceType::Cpu => 3,
        _ => 4,
    }
}

/// What kind of device a run draws on, for the graphics defaults' tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HwClass {
    /// A discrete GPU.
    Discrete,
    /// A discrete GPU with less than [`SMALL_CARD`] of its own memory.
    SmallCard,
    /// An integrated GPU.
    Integrated,
    /// A portability-subset (tiled) device, a virtual or a CPU one.
    Mobile,
}

/// Below this a discrete card's own memory is short for a map in a large window
/// (about 3 GB) beside the other programs. Between the cards sold with 4 GB and
/// those with 6 GB, which tell a few hundred MiB less than that at most.
const SMALL_CARD: u64 = 4608 << 20;

/// A device's class: a portability subset is mobile whatever its type; `own`
/// is the memory of its own, bytes, which tells the discrete ones apart.
pub(crate) const fn hw_class(
    kind: PhysicalDeviceType,
    portability_subset: bool,
    own: u64,
) -> HwClass {
    if portability_subset {
        return HwClass::Mobile;
    }
    match kind {
        PhysicalDeviceType::DiscreteGpu if own < SMALL_CARD => HwClass::SmallCard,
        PhysicalDeviceType::DiscreteGpu => HwClass::Discrete,
        PhysicalDeviceType::IntegratedGpu => HwClass::Integrated,
        _ => HwClass::Mobile,
    }
}

/// The class of the device [`RenderDevice::new`] would pick by type rank,
/// read from a headless instance before any window or device exists;
/// `None` without a loader or a device. Assumed: the same pick (the surface's
/// present support and the bindless floor are not asked here).
#[must_use]
pub fn hw_probe() -> Option<HwClass> {
    let instance = crate::instance::headless_instance().ok()?;
    let best = physical_devices(&instance)
        .ok()?
        .into_iter()
        .min_by_key(|d| device_rank(d.properties().device_type))?;
    Some(crate::card_memory::class_of(&best))
}

/// A device that meets the requirement: its type rank, its bindless floor
/// answer ([`bindless_floor`]) and the device itself.
type Candidate<T> = (u8, Result<DeviceFeatures, RenderError>, T);

/// The best-ranked candidate that meets the bindless floor, with its
/// features; when none does, the best-ranked one's refusal, so the error
/// still names what is missing. `None` with no candidate. Equal ranks keep
/// their enumeration order.
fn best_candidate<T>(
    mut candidates: Vec<Candidate<T>>,
) -> Option<Result<(T, DeviceFeatures), RenderError>> {
    candidates.sort_by_key(|(rank, floor, _)| (floor.is_err(), *rank));
    let (_, floor, device) = candidates.into_iter().next()?;
    Some(floor.map(|features| (device, features)))
}

fn select_physical_device(
    instance: &Arc<Instance>,
    surface: Option<&Surface>,
    required_extensions: &DeviceExtensions,
) -> Result<(Arc<PhysicalDevice>, u32, DeviceFeatures), RenderError> {
    let requirement = if surface.is_some() {
        "graphics and presentation"
    } else {
        "graphics"
    };

    let mut candidates: Vec<Candidate<(Arc<PhysicalDevice>, u32)>> = Vec::new();

    for physical_device in physical_devices(instance)? {
        if !physical_device
            .supported_extensions()
            .contains(required_extensions)
        {
            continue;
        }

        let family = physical_device
            .queue_family_properties()
            .iter()
            .enumerate()
            .find_map(|(index, properties)| {
                if !properties.queue_flags.intersects(QueueFlags::GRAPHICS) {
                    return None;
                }
                let index = u32::try_from(index).ok()?;
                match surface {
                    // `surface_support` can fail; a device that cannot answer
                    // the question is not a device we present on, so an error
                    // is the same as a `false` here and is not worth
                    // propagating past the other candidates.
                    Some(surface) => physical_device
                        .surface_support(index, surface)
                        .unwrap_or(false)
                        .then_some(index),
                    None => Some(index),
                }
            });

        if let Some(family) = family {
            let properties = physical_device.properties();
            let rank = device_rank(properties.device_type);
            let floor = bindless_floor(
                &properties.device_name,
                properties.driver_id,
                bindless_features(&physical_device),
            );
            candidates.push((rank, floor, (physical_device, family)));
        }
    }

    let ((physical_device, family), features) =
        best_candidate(candidates).ok_or(RenderError::NoQueueFamily(requirement))??;
    Ok((physical_device, family, features))
}

#[cfg(test)]
mod tests {
    use vulkano::device::physical::PhysicalDeviceType;

    use super::{HwClass, device_rank, hw_class};

    /// The tier's classes: a portability subset is mobile whatever its
    /// type; virtual and CPU devices are mobile; the memory of its own makes a
    /// discrete card a small one, and no other device.
    ///
    /// Fails when the memory is asked of an integrated GPU too, or with a limit
    /// of 4 GiB.
    #[test]
    fn device_classes_for_the_tiers() {
        const MIB: u64 = 1 << 20;
        let discrete = |mib: u64| hw_class(PhysicalDeviceType::DiscreteGpu, false, mib * MIB);
        for mib in [2048, 3072, 4043, 4096, 4607] {
            assert_eq!(discrete(mib), HwClass::SmallCard, "{mib}");
        }
        for mib in [4608, 5632, 6144, 16384] {
            assert_eq!(discrete(mib), HwClass::Discrete, "{mib}");
        }
        assert_eq!(
            hw_class(PhysicalDeviceType::IntegratedGpu, false, 512 * MIB),
            HwClass::Integrated
        );
        assert_eq!(
            hw_class(PhysicalDeviceType::IntegratedGpu, true, 0),
            HwClass::Mobile
        );
        for kind in [PhysicalDeviceType::VirtualGpu, PhysicalDeviceType::Cpu] {
            assert_eq!(hw_class(kind, false, 0), HwClass::Mobile);
        }
    }

    #[test]
    fn discrete_outranks_integrated_outranks_software() {
        assert!(
            device_rank(PhysicalDeviceType::DiscreteGpu)
                < device_rank(PhysicalDeviceType::IntegratedGpu)
        );
        assert!(
            device_rank(PhysicalDeviceType::IntegratedGpu) < device_rank(PhysicalDeviceType::Cpu)
        );
        // The software rasteriser must still be selectable -- it is what a
        // headless CI runner has, and the offscreen render is meant to run there.
        assert!(device_rank(PhysicalDeviceType::Cpu) < u8::MAX);
    }

    /// A better-ranked device below the floor does not hide one that meets
    /// it; with none meeting it, the best-ranked refusal is reported; with no
    /// candidate there is no answer.
    #[test]
    fn selection_skips_a_better_ranked_device_below_the_floor() {
        use super::{RenderError, best_candidate, bindless_floor};
        use vulkano::device::{DeviceFeatures, physical::DriverId};
        let wanted = DeviceFeatures {
            multi_draw_indirect: true,
            ..DeviceFeatures::empty()
        };
        let discrete = device_rank(PhysicalDeviceType::DiscreteGpu);
        let integrated = device_rank(PhysicalDeviceType::IntegratedGpu);
        let cpu = device_rank(PhysicalDeviceType::Cpu);
        let picked = best_candidate(vec![
            (
                discrete,
                bindless_floor("old discrete", None, None),
                "old discrete",
            ),
            (
                cpu,
                bindless_floor("lavapipe", None, Some(wanted)),
                "lavapipe",
            ),
            (
                integrated,
                bindless_floor("igpu", None, Some(wanted)),
                "igpu",
            ),
        ]);
        assert!(
            matches!(&picked, Some(Ok(("igpu", f))) if *f == wanted),
            "{picked:?}"
        );

        let refused = best_candidate(vec![
            (cpu, bindless_floor("lavapipe", None, None), "lavapipe"),
            (
                discrete,
                bindless_floor("dzn", Some(DriverId::MesaDozen), Some(wanted)),
                "dzn",
            ),
        ]);
        assert!(
            matches!(
                &refused,
                Some(Err(RenderError::BelowCapabilityFloor { device, .. })) if device == "dzn"
            ),
            "{refused:?}"
        );
        assert!(best_candidate::<()>(Vec::new()).is_none());
    }

    /// A device with the bindless features passes the
    /// floor; one without, and Mesa's Dozen even with them, are refused with
    /// `BelowCapabilityFloor`. **Fails if** either refusal stops, or a capable
    /// non-Dozen device is refused.
    #[test]
    fn the_bindless_features_are_the_device_floor() {
        use super::{RenderError, bindless_floor};
        use vulkano::device::{DeviceFeatures, physical::DriverId};
        let wanted = DeviceFeatures {
            multi_draw_indirect: true,
            ..DeviceFeatures::empty()
        };
        for driver in [
            None,
            Some(DriverId::NvidiaProprietary),
            Some(DriverId::IntelOpenSourceMesa),
            Some(DriverId::MesaLLVMpipe),
        ] {
            assert_eq!(
                bindless_floor("gpu", driver, Some(wanted)).ok(),
                Some(wanted),
                "{driver:?}"
            );
            assert!(
                matches!(
                    bindless_floor("gpu", driver, None),
                    Err(RenderError::BelowCapabilityFloor { .. })
                ),
                "{driver:?}"
            );
        }
        assert!(matches!(
            bindless_floor("dzn", Some(DriverId::MesaDozen), Some(wanted)),
            Err(RenderError::BelowCapabilityFloor { .. })
        ));
    }

    /// Descriptor indexing, `multiDrawIndirect` and
    /// `drawIndirectFirstInstance` are all the floor. **Fails if** a device
    /// lacking either indirect feature, descriptor indexing or Vulkan 1.2
    /// passes, or a device offering all of them is refused.
    #[test]
    fn the_indirect_draw_features_are_required() {
        use super::floor_features;
        use vulkano::device::DeviceFeatures;
        let full = DeviceFeatures {
            runtime_descriptor_array: true,
            descriptor_binding_partially_bound: true,
            descriptor_binding_variable_descriptor_count: true,
            shader_sampled_image_array_non_uniform_indexing: true,
            multi_draw_indirect: true,
            draw_indirect_first_instance: true,
            ..DeviceFeatures::empty()
        };
        assert_eq!(floor_features(true, &full), Some(full));
        for lacking in [
            DeviceFeatures {
                multi_draw_indirect: false,
                ..full
            },
            DeviceFeatures {
                draw_indirect_first_instance: false,
                ..full
            },
            DeviceFeatures {
                runtime_descriptor_array: false,
                ..full
            },
        ] {
            assert_eq!(floor_features(true, &lacking), None);
        }
        assert_eq!(floor_features(false, &full), None);
    }
}
