//! The Vulkan renderer (vulkano): the world scene (terrain, props, agents,
//! water, sky, particles, shadows), the post passes and the UI.
//!
//! The only crate permitted to depend on vulkano. Consumes renderer-neutral
//! data produced upstream; never reaches back into parsers or the network.
//!
//! # The seam, and what is on each side of it
//!
//! This crate is *the* graphics seam: vulkano sits behind it and its types do
//! not become part of Eden's inter-crate ABI. The window half of that seam has
//! one rule this crate is built around:
//!
//! > `eden-render` does not gain an edge to `eden-platform` and may not name
//! > `winit`. It **receives** a window handle; it does not open a window.
//!
//! The handle arrives as `raw_window_handle::HasWindowHandle` /
//! `HasDisplayHandle` -- a 40-line type definition owned by neither side, which
//! `winit` implements and `vulkano::swapchain::Surface::from_window` consumes.
//! The practical consequence is the reason for the rule: everything except
//! [`swapchain`] is buildable and testable with **no event loop and no display
//! server**, which is what makes the offscreen path in [`offscreen`] a CI test
//! rather than a thing that only runs on someone's desk.
//!
//! # Entry points
//!
//! | Module | What it is |
//! |---|---|
//! | [`instance`] | `Instance`, with `VK_KHR_portability_enumeration` always enabled |
//! | [`device`], [`capability`] | `Device` and queue; the portability capability profile |
//! | [`offscreen`] | rendering to an offscreen image, read back |
//! | [`swapchain`] | `Surface::from_window`, swapchain, resize, acquire/present |
//! | [`ui`] | tessellated UI meshes drawn into a target |
//! | [`scene`] | the world scene the map and agent layers load into |
//!
//! [`compose`] sits above them and is what the composition root calls:
//! [`OffscreenUi`] and [`WindowUi`] expose the whole path **without a vulkano
//! type on their surface**, which `eden-cli` needs because it may not name
//! vulkano.
//!
//! # Shaders
//!
//! `vulkano-shaders` is refused, and the `.spv` artefacts are
//! checked in beside their GLSL. See the private `shaders` module for the rebuild command and the
//! drift guard.
//!
//! # Colour space
//!
//! Every render target in this crate is a **non-sRGB `UNORM`** format. See
//! the `texture` module for why, and [`swapchain`] for how a surface format is chosen to
//! honour it.

pub mod agent;
pub mod agent_markers;
pub mod agent_shadow;
mod anisotropy;
pub mod antialias;
pub mod bmp;
pub mod build_queue;
pub mod camera;
pub mod capability;
pub mod card_memory;
pub mod compose;
pub mod controls;
pub mod day_clouds;
pub mod day_finish;
#[cfg(test)]
mod day_shot;
pub mod day_sky;
pub mod day_stars;
pub mod day_water;
pub mod debug_lines;
pub mod depth_pick;
mod descriptor_budget;
mod descriptor_sets;
pub mod device;
mod device_memory;
pub mod distort;
pub mod dx9s;
pub mod env_probe;
pub mod error;
pub mod face_cull;
mod fast_hash;
pub mod footprints;
pub mod frame_gate;
mod host_buffer;
mod texture_registry;
// The air's fog pass.
pub mod fog;
// The fog's froxel volume.
pub mod fxaa;
pub mod glow;
/// Tests that need a real Vulkan device. See the module docs for the skip gate.
#[cfg(test)]
mod gpu_tests;
pub mod gpu_timing;
mod ground_warm;
pub mod instance;
mod lazy_pipelines;
pub mod light;
pub mod map_light;
mod marker_layer;
pub mod mesh;
/// The mesh pass's picture tests: the synthetic fixtures and the retail character.
#[cfg(test)]
mod mesh_picture_tests;
pub mod motion_blur;
pub mod offscreen;
pub mod offscreen_map;
mod oit;
pub mod pipeline_cache;
mod pipeline_util;
pub mod png;
pub mod point_lights;
pub mod post;
// The Tracy profiler's zones (the `tracy` feature).
pub mod profile;
// The probe's cube and face recording.
mod probe_target;
pub mod render_scale;
mod render_workers;
pub mod scene;
pub mod select_ring;
mod shaders;
pub mod shadow;
pub mod sky;
mod submit;
pub mod swapchain;
pub mod switches;
pub mod terrain;
mod tex_flags;
mod texture;
pub mod ui;
pub mod ui_viewport;
mod untracked;
mod vertex;
pub mod water;
pub mod window_readback;
pub use render_workers::Workers;
mod world_frame;
mod world_layer;
mod world_order;

pub use anisotropy::{StageSampling, TEX_FILTER_SWITCH};
pub use capability::{CapabilityProfile, PortabilityCapability};
pub use compose::{CpuPhase, Frame, FramePhases, OffscreenUi, QueuedPipelines, WindowUi};
pub use debug_lines::{DebugLine, DebugLinePass, DepthMode};
pub use device::RenderDevice;
pub use device_memory::MemoryStats;
pub use error::RenderError;
pub use face_cull::FaceCull;
pub use mesh::{
    AlphaTest, AtlasId, Blend, BlendFactor, DepthFunc, DepthRule, DrawAlpha, DrawBand,
    DrawInstance, DrawPhase, FogTarget, GpuMesh, MAX_TSS_STAGES, MeshDraw, MeshPass, NO_LIGHTS,
    PaletteRows, PaletteWindow, PipelineStats, RecordStats, STAGE_CLAMP_ENV, StageAxes, StageClamp,
    StageDesc, StageMaterial, StageProgram, StageRefusal, StageTexCoord, Transform, TssArg,
    TssArgRef, TssChannel, TssOp, UvAffine,
};
pub use offscreen::{OffscreenQuad, OffscreenTarget};
pub use scene::{
    DepthAttachment, InstancedCensus, PartDrop, PartVerdict, Scene, VisCells, VisPlane, VisPlanes,
    outside_frustum, types::LaterPass, types::PartAppearance, types::PartGeometry, types::PartId,
    types::ReflectClass, types::Reflected, types::SceneCamera, types::ScenePose,
    types::SiblingBound, types::SoftAlpha, types::Subject,
};
pub use swapchain::{FRAMES_IN_FLIGHT_SWITCH, FramesInFlight, SwapchainFrame, SwapchainTarget};
pub use texture::{
    BlockFormat, BlockImage, TEXTURE_LOD_SWITCH, TextureStats, texture_lod, texture_stats,
};
pub use ui::{UiMesh, UiPass, UiRect, UiTextureId, UiTextureUpload, UiVertex};
pub use window_readback::Screenshot;
pub use world_frame::{ComingDay, WorldFrame};
