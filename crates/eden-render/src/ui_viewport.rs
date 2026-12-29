//! 3D scenes drawn **inside** the UI pass, at a game frame's place in the paint
//! order (mechanism A).
//!
//! # What this does
//!
//! A 3D scene is drawn straight into the current UI target, between the UI batch
//! before it and the one after it, with:
//!
//! * the mesh viewport at the snapped frame rect, clipped to the aligned clip
//!   by depth (below);
//! * a perspective fitted to the snapped rect: [`Scene::record`] takes the
//!   rect's size as its extent, so the aspect is the rect's;
//! * the scene's own [`SceneCamera`] / [`ScenePose`](crate::ScenePose), set by
//!   the composition root, and its own [`LightRig`];
//! * a clear of depth only (assumed to be the client's),
//!   `vkCmdClearAttachments` limited to the rect;
//! * fog off, [`FOG_OFF`].
//!
//! Nothing depth-sorts the UI against the model: the UI pipelines neither test
//! nor write depth (`ui::ui_depth_state`), so a later window, a popup or egui
//! covers the scene because it is recorded after it.
//!
//! # Clipping to the window without a scissor
//!
//! The mesh pipelines have a static, unbounded scissor, and the viewport alone
//! clips to the frame rect, not to its window. So the depth clear does the
//! rest: it writes `1.0` (the far plane) on `rect ∩ clip` and `0.0` on the rest
//! of the rect. The mesh pass tests `LESS_OR_EQUAL`, so a fragment of the scene
//! outside the clip fails against `0.0` unless it lies exactly on the near
//! plane. **A part drawn with its depth test off would escape the window's
//! clip** (never outside the frame rect); no character part does that today.
//!
//! # State
//!
//! A slot leaves the mesh pipeline, its descriptor sets and its viewport bound.
//! [`UiPass::record`] rebinds all of them (pipeline, viewport, push constants,
//! scissor, descriptor set, buffers) at the start of every call, so the UI that
//! follows a slot starts from a clean slate. [`record_segments`] is the one
//! walk that interleaves the two, so there is no second order to keep in step.
//!
//! # One scene per slot per frame
//!
//! A [`Scene`]'s mesh pass holds **one** camera buffer, rewritten per record
//! (`MeshPass::camera_buffer`). The same scene recorded twice into one command
//! buffer would draw both slots with the second camera, so
//! [`record_segments`] refuses a scene id that appears twice.
//!
//! # Mechanism B: scenes rendered into textures
//!
//! The character-select cards are the client's other form: each card's
//! character is rendered into a 128 × 128 texture over the card's own
//! background, before the carousel samples it. Here a **target** is a colour
//! image with its own depth and its own [`Scene`], built against this module's
//! target render pass:
//!
//! * a 128×128 target: [`UiViewports::add_target_scene`] allocates the image at
//!   the caller's extent;
//! * the card's background, one image over the whole target, drawn first:
//!   [`TargetBackground`], the image copied in, or a colour cleared, before the
//!   scene;
//! * the models rendered into the target: [`UiViewports::prepare_targets`], one
//!   render pass per target, **before** the UI pass, in the same command buffer;
//! * the target shown over the card: [`UiPass`] samples the image under the
//!   caller's [`UiTextureId`] (linear, clamped), bound by `UiPass::bind_view`.
//!
//! **A target's alpha is not coverage.** An opaque part writes whatever alpha
//! its texture carries (a composite armour atlas often carries 0). So a target
//! is drawn with `UiBlend::Opaque`, and a picture read back from the
//! framebuffer is opaque (the window presents opaque).
//!
//! A target renders when it is created and when its scene is touched through
//! [`UiViewports::target_scene`]. Otherwise the image keeps its texels across
//! frames, and across a re-bind when the UI pass lost its binding (the caller
//! freed the id): Eden's cards are still poses, so re-rendering them would
//! draw the same picture. Each target render pass begins and ends inside
//! `prepare_targets`, and every UI and slot record rebinds its own state, so
//! nothing a target binds leaks into the UI pass.
//!
//! # Building a target away from the frame
//!
//! A card's first render is expensive: building the scene's pipelines took
//! ~33 ms apiece on one machine, and a shared
//! `VkPipelineCache` did not change that. So a [`TargetBuilder`] (`Send`)
//! builds, loads and renders a whole target on another thread, with its own
//! submit and wait, and hands back a [`BuiltTarget`].
//! [`UiViewports::show_target`] puts it under a UI texture id without
//! rendering it again, and [`UiViewports::take_target`] takes it back out
//! with its texels (a card leaving the ring). Nothing here decides when. The
//! composition root does.
//!
//! A slot scene is built the same way: a [`SceneBuilder`] loads one on
//! another thread and [`UiViewports::show_scene`] puts it in its slot (the
//! in-world paper dolls, which decode and upload on a worker).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use vulkano::{
    buffer::Subbuffer,
    command_buffer::{
        AutoCommandBufferBuilder, ClearAttachment, ClearRect, CopyBufferToImageInfo,
        PrimaryAutoCommandBuffer, RenderPassBeginInfo, SubpassBeginInfo, SubpassContents,
        SubpassEndInfo,
    },
    format::{ClearColorValue, ClearValue},
    image::{Image, ImageCreateInfo, ImageType, ImageUsage, view::ImageView},
    memory::allocator::AllocationCreateInfo,
    pipeline::graphics::viewport::Scissor,
    render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass, Subpass},
};

use crate::{
    device::RenderDevice,
    error::RenderError,
    light::LightRig,
    offscreen::OFFSCREEN_FORMAT,
    scene::{DepthAttachment, Scene, types::SceneCamera},
    texture::check_rgba8_len,
    ui::{UiPass, UiRect, UiSegment, UiTextureId},
};

/// `MeshPass::set_fog`'s fog-off constant: a UI 3D scene has no haze, as in
/// the client.
pub const FOG_OFF: [f32; 4] = [0.0, 1.0, 0.0, 0.0];

/// What a slot draws.
#[derive(Debug)]
enum Content {
    /// A scene, fitted to the slot.
    Scene(Box<Scene>),
    /// A solid colour over the visible part of the slot: the dummy scene the
    /// placement tests use, exact to the texel.
    Solid([f32; 4]),
}

/// What a render target draws.
#[derive(Debug)]
enum TargetContent {
    /// A scene over the target's background.
    Scene(Box<Scene>),
    /// The background alone: a test dummy.
    Solid,
}

/// What a render target shows under its scene: the card's background, one
/// 128² image over the whole target.
#[derive(Debug, Clone, Copy)]
pub enum TargetBackground<'a> {
    /// A flat colour, straight RGBA `0..=1`.
    Colour([f32; 4]),
    /// Straight `R8G8B8A8` texels at exactly the target's extent.
    Image(&'a [u8]),
}

/// A [`TargetBackground`] the target holds between renders.
#[derive(Debug)]
enum Background {
    Colour([f32; 4]),
    /// Staged once, copied into the target before each render.
    Image(Subbuffer<[u8]>),
}

/// A render target the UI samples under a texture id (mechanism B).
#[derive(Debug)]
struct Target {
    /// The id the UI pass samples the image by.
    texture: UiTextureId,
    /// The UI pass samples THIS image under `texture`. False for a new
    /// target, which may replace one bound under the same id.
    bound: bool,
    body: TargetBody,
}

/// A scene rendered into its own texture before the UI pass: the image and
/// what draws into it, whoever samples it.
#[derive(Debug)]
struct TargetBody {
    /// Texels.
    extent: [u32; 2],
    /// The colour image's view, bound into the UI pass.
    view: Arc<ImageView>,
    framebuffer: Arc<Framebuffer>,
    /// Under the scene.
    background: Background,
    content: TargetContent,
    /// Render on the next [`UiViewports::prepare_targets`]: until a frame
    /// that rendered it is submitted ([`UiViewports::frame_submitted`]).
    dirty: bool,
    /// Test only: how many times it rendered.
    #[cfg(test)]
    renders: u32,
}

/// A render target that no UI texture samples: built by a [`TargetBuilder`]
/// (rendered, unless it has no scene) or taken back out of a
/// [`UiViewports`] with its texels. `Send`, so it is built off the frame.
#[derive(Debug)]
pub struct BuiltTarget(TargetBody);

impl BuiltTarget {
    /// Frees the target's [`Scene`] and what it alone holds: its mesh pass
    /// with the geometry pages and its uploaded textures. The target keeps its colour
    /// image with the texels it was rendered with, its depth attachment and
    /// its background, and shows as it is: it is never rendered again unless
    /// it was never rendered (then it renders its background alone).
    /// For a target that is a still picture once built: it exists so that a
    /// kept creation doll releases its scene's geometry pages (at least
    /// 16 MiB vertex + 4 MiB index each, `mesh/upload.rs` `new_page`) and
    /// holds only its image. Never pass its id to [`UiViewports::target_scene`]:
    /// that marks it for rendering, and it would render its background alone.
    pub fn drop_scene(&mut self) {
        self.0.content = TargetContent::Solid;
    }
}

/// Builds render targets on any thread, against the same target render pass
/// as the [`UiViewports`] it came from ([`UiViewports::target_builder`]).
#[derive(Debug, Clone)]
pub struct TargetBuilder {
    device: RenderDevice,
    target_subpass: Subpass,
}

impl TargetBuilder {
    /// A target that shows `background` alone. It renders (a copy or a
    /// clear) at its first [`UiViewports::prepare_targets`].
    ///
    /// # Errors
    ///
    /// As [`UiViewports::add_target_scene`]'s extent and background checks.
    pub fn background(
        &self,
        extent: [u32; 2],
        background: TargetBackground<'_>,
    ) -> Result<BuiltTarget, RenderError> {
        new_target(
            &self.device,
            &self.target_subpass,
            extent,
            background,
            TargetContent::Solid,
        )
        .map(BuiltTarget)
    }

    /// A target like [`UiViewports::add_target_scene`]'s, with its scene
    /// loaded by `load`, **rendered once here** with its own submit, and
    /// waited for: showing it renders nothing more. This is where the scene's
    /// pipelines are built, so run it off the frame.
    ///
    /// # Errors
    ///
    /// As [`UiViewports::add_target_scene`], whatever `load` returns, and
    /// [`RenderError::Vulkan`] for the submission.
    pub fn scene(
        &self,
        extent: [u32; 2],
        background: TargetBackground<'_>,
        framing: SceneCamera,
        rig: LightRig,
        load: impl FnOnce(&mut Scene) -> Result<(), RenderError>,
    ) -> Result<BuiltTarget, RenderError> {
        use vulkano::{command_buffer::CommandBufferUsage, sync::GpuFuture as _};

        let depth = DepthAttachment::new(&self.device)?;
        let mut scene = Scene::new(&self.device, &self.target_subpass, depth, framing, rig)?;
        // Rendered once, below: a miss is built here, whatever the device's
        // rule for frames (`RenderDevice::set_record_builds_off_thread`).
        scene.set_async_pipelines(false);
        scene.set_fog(FOG_OFF, [0.0; 4])?;
        load(&mut scene)?;
        // Built here, on the builder's thread, so the render below builds
        // none; a later card reuses them.
        scene.prepare_pipelines()?;
        let mut body = new_target(
            &self.device,
            &self.target_subpass,
            extent,
            background,
            TargetContent::Scene(Box::new(scene)),
        )?;
        let mut builder = AutoCommandBufferBuilder::primary(
            self.device.command_buffer_allocator(),
            self.device.queue().queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )
        .map_err(RenderError::vulkan("begin a UI render target build"))?;
        body.render(&mut builder)?;
        let commands = builder
            .build()
            .map_err(RenderError::vulkan("build a UI render target build"))?;
        // The frame gate's queued host writes first.
        self.device.frame_gate().apply()?;
        let submitted = vulkano::sync::now(Arc::clone(self.device.device()))
            .then_execute(Arc::clone(self.device.queue()), commands)
            .map_err(RenderError::vulkan("submit a UI render target build"))?;
        // A refused submission is this doll's error.
        crate::submit::Submit::finished(submitted, "finish a UI render target build")?;
        body.dirty = false;
        Ok(BuiltTarget(body))
    }
}

/// A slot scene (mechanism A) loaded away from the frame by a
/// [`SceneBuilder`], put in place by [`UiViewports::show_scene`]. `Send`.
#[derive(Debug)]
pub struct BuiltScene(Box<Scene>);

/// Builds slot scenes on any thread, against the UI subpass of the
/// [`UiViewports`] it came from ([`UiViewports::scene_builder`]): a paper
/// doll's decode, uploads and pipelines leave the frame.
#[derive(Debug, Clone)]
pub struct SceneBuilder {
    device: RenderDevice,
    subpass: Subpass,
}

impl SceneBuilder {
    /// A scene like [`UiViewports::add_scene`]'s (fog off), loaded by `load`
    /// here. Uploads `load` makes submit and wait on this thread; pipelines
    /// are built here only if `load` asks (`Scene::prepare_pipelines`).
    ///
    /// # Errors
    ///
    /// As [`UiViewports::add_scene`], and whatever `load` returns.
    pub fn scene(
        &self,
        framing: SceneCamera,
        rig: LightRig,
        load: impl FnOnce(&mut Scene) -> Result<(), RenderError>,
    ) -> Result<BuiltScene, RenderError> {
        // The slot draws into the UI pass's depth image; this one is never
        // bound, and allocates nothing until `view_for`, which nothing calls.
        let depth = DepthAttachment::new(&self.device)?;
        let mut scene = Scene::new(&self.device, &self.subpass, depth, framing, rig)?;
        scene.set_fog(FOG_OFF, [0.0; 4])?;
        load(&mut scene)?;
        Ok(BuiltScene(Box::new(scene)))
    }
}

/// The scenes the UI can host, by the composition root's id: in-order slots
/// (mechanism A) and render targets (mechanism B).
///
/// Built against the UI pass's own subpass, which must carry a depth
/// attachment.
#[derive(Debug)]
pub struct UiViewports {
    device: RenderDevice,
    subpass: Subpass,
    contents: BTreeMap<u32, Content>,
    /// A colour clear under a slot's scene, by slot id.
    slot_clears: BTreeMap<u32, [f32; 4]>,
    /// The render pass every target is drawn in: [`OFFSCREEN_FORMAT`] colour,
    /// stored, and a depth attachment cleared and discarded.
    target_subpass: Subpass,
    targets: BTreeMap<u32, Target>,
    /// The cleared slots drawn off the UI pass
    /// ([`UiViewports::set_slot_offscreen`]).
    slot_targets: BTreeMap<u32, slot_target::Offscreen>,
    /// A scene's water ([`UiViewports::set_scene_water`]).
    waters: BTreeMap<u32, scene_water::SceneWater>,
}

pub mod scene_water;
mod slot_target;

/// Records `scene` at `origin` over `size` pixels, with its `water`
/// spliced in at the water band when it has one.
fn record_scene(
    scene: &mut Scene,
    water: Option<&mut scene_water::SceneWater>,
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    (origin, size): ([f32; 2], [u32; 2]),
) -> Result<(), RenderError> {
    let Some(water) = water else {
        return scene.record(builder, size);
    };
    let mut splices: Vec<_> = water.splice(scene, (origin, size))?.into_iter().collect();
    scene.record_with(builder, size, &mut splices)
}

impl UiViewports {
    /// Scenes for the UI pass in `subpass`.
    ///
    /// # Errors
    ///
    /// [`RenderError::NoDepthAttachment`] if `subpass` has no depth attachment;
    /// [`RenderError::NoDepthFormat`] and [`RenderError::Vulkan`] if the
    /// target render pass cannot be built.
    pub fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        if subpass.subpass_desc().depth_stencil_attachment.is_none() {
            return Err(RenderError::NoDepthAttachment);
        }
        Ok(Self {
            device: device.clone(),
            subpass: subpass.clone(),
            contents: BTreeMap::new(),
            slot_clears: BTreeMap::new(),
            target_subpass: target_subpass(device)?,
            targets: BTreeMap::new(),
            slot_targets: BTreeMap::new(),
            waters: BTreeMap::new(),
        })
    }

    /// OURS: slot `id`, when it has a colour clear
    /// ([`UiViewports::set_slot_clear`]), renders off the UI pass at the
    /// world's MSAA ([`crate::antialias::AntiAlias::requested`], clamped as
    /// the world's) and render scale
    /// ([`crate::render_scale::RenderScale::requested`]), and the UI pass
    /// samples it as `texture` at its place (`None`: back in the UI pass).
    /// At one sample and 100 % it draws in the UI pass as before.
    pub fn set_slot_offscreen(&mut self, id: u32, texture: Option<UiTextureId>) {
        let old = match texture {
            Some(texture) => self
                .slot_targets
                .insert(id, slot_target::Offscreen::new(texture)),
            None => self.slot_targets.remove(&id),
        };
        if old.is_some_and(|o| o.on_target)
            && let Some(Content::Scene(scene)) = self.contents.get_mut(&id)
        {
            scene.set_subpass(&self.subpass);
        }
    }

    /// Renders every offscreen slot `segments` names (each in
    /// its own pass, before the UI pass on a target of `extent`) and binds
    /// its image into `pass`; every other slot's scene is put back in the UI
    /// pass. Call where [`UiViewports::prepare_targets`] is called.
    ///
    /// # Errors
    ///
    /// As [`Scene::record`], [`Scene::prepare_pipelines`] and
    /// `UiPass::bind_view`; [`RenderError::Vulkan`] for a target or pass that
    /// cannot be made.
    pub fn prepare_slots(
        &mut self,
        pass: &mut UiPass,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        segments: &[UiSegment<'_>],
    ) -> Result<(), RenderError> {
        let samples =
            crate::antialias::samples_for(&self.device, crate::antialias::AntiAlias::requested());
        let scale = crate::render_scale::RenderScale::requested();
        self.prepare_slots_at(pass, builder, (extent, segments), (samples, scale))
    }

    /// [`UiViewports::prepare_slots`] at `samples` (one the device takes)
    /// and `scale`, the switches' or a test's.
    #[allow(
        clippy::too_many_lines,
        reason = "`prepare_slots_at`'s steps in order, each named"
    )]
    fn prepare_slots_at(
        &mut self,
        pass: &mut UiPass,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        (extent, segments): ([u32; 2], &[UiSegment<'_>]),
        (samples, scale): (
            vulkano::image::SampleCount,
            crate::render_scale::RenderScale,
        ),
    ) -> Result<(), RenderError> {
        use vulkano::image::SampleCount;
        let plain = samples == SampleCount::Sample1 && scale.percent() == 100;
        for offscreen in self.slot_targets.values_mut() {
            offscreen.drawn = false;
        }
        for segment in segments.iter().filter(|_| !plain) {
            let UiSegment::Scene { id, viewport, clip } = *segment else {
                continue;
            };
            let (Some(offscreen), Some(rgba), Some(Content::Scene(scene))) = (
                self.slot_targets.get_mut(&id),
                self.slot_clears.get(&id),
                self.contents.get_mut(&id),
            ) else {
                continue;
            };
            let Some(slot) = Slot::new(extent, viewport, clip) else {
                continue;
            };
            // The world's rounding and size limit (`RenderScale::world_extent`).
            let size = scale.world_extent(slot.size, self.device.max_texture_side());
            if offscreen
                .target
                .as_ref()
                .is_none_or(|t| t.extent != size || t.samples != samples)
            {
                let old = offscreen.target.take();
                let target =
                    slot_target::SlotTarget::new(&self.device, size, samples, old.as_ref())?;
                // A resize keeps the pass (compatible); new samples do not.
                if old.is_none_or(|o| o.samples != samples) {
                    offscreen.on_target = false;
                }
                offscreen.target = Some(target);
            }
            let Some(target) = offscreen.target.as_mut() else {
                continue;
            };
            if !offscreen.on_target {
                scene.set_subpass(&target.subpass);
                // Built now, as the load built the UI pass's: no frame shows
                // the slot empty while an async miss builds.
                scene.prepare_pipelines()?;
                offscreen.on_target = true;
            }
            // The water's reflection, before the slot's pass.
            if let Some(water) = self.waters.get_mut(&id) {
                water.record_reflection(scene, builder, size)?;
            }
            let clear_values = vec![Some(ClearValue::Float(*rgba)), Some(ClearValue::Depth(1.0))];
            builder
                .begin_render_pass(
                    RenderPassBeginInfo {
                        clear_values,
                        ..RenderPassBeginInfo::framebuffer(Arc::clone(&target.framebuffer))
                    },
                    SubpassBeginInfo {
                        contents: SubpassContents::Inline,
                        ..SubpassBeginInfo::default()
                    },
                )
                .map_err(RenderError::vulkan("begin a pregame slot pass"))?;
            scene.set_viewport_origin([0.0, 0.0]);
            record_scene(scene, self.waters.get_mut(&id), builder, ([0.0, 0.0], size))?;
            builder
                .end_render_pass(SubpassEndInfo::default())
                .map_err(RenderError::vulkan("end a pregame slot pass"))?;
            crate::untracked::resolve_samples(builder, target.resolve.as_ref())?;
            if !target.bound || !pass.has_texture(offscreen.texture) {
                pass.bind_view(offscreen.texture, Arc::clone(&target.resolved))?;
                target.bound = true;
            }
            offscreen.drawn = true;
        }
        // A slot not drawn offscreen draws in the UI pass this frame (or not
        // at all): its scene goes back to the UI subpass; off, its memory goes.
        for (id, offscreen) in &mut self.slot_targets {
            if offscreen.drawn {
                continue;
            }
            if plain {
                offscreen.target = None;
            }
            if std::mem::take(&mut offscreen.on_target)
                && let Some(Content::Scene(scene)) = self.contents.get_mut(id)
            {
                scene.set_subpass(&self.subpass);
            }
        }
        // A water slot drawn in the UI pass takes its reflection
        // here, before that pass begins.
        for segment in segments {
            let UiSegment::Scene { id, viewport, clip } = *segment else {
                continue;
            };
            let drawn = self.slot_targets.get(&id).is_some_and(|o| o.drawn);
            let (false, Some(water), Some(Content::Scene(scene)), Some(slot)) = (
                drawn,
                self.waters.get_mut(&id),
                self.contents.get_mut(&id),
                Slot::new(extent, viewport, clip),
            ) else {
                continue;
            };
            water.record_reflection(scene, builder, slot.size)?;
        }
        Ok(())
    }

    /// The texture slot `id` drew into this frame
    /// ([`UiViewports::prepare_slots`]), when it did.
    fn slot_texture(&self, id: u32) -> Option<UiTextureId> {
        self.slot_targets
            .get(&id)
            .filter(|offscreen| offscreen.drawn)
            .map(|offscreen| offscreen.texture)
    }

    /// Clears slot `id`'s visible rect to `rgba` (straight, `0..=1`) before
    /// its scene draws, or not at all (`None`, the default: the UI behind
    /// shows through, as around the paper doll). The pregame world is the
    /// user: it fills the screen, and the chapter's clear colour is its sky.
    pub fn set_slot_clear(&mut self, id: u32, rgba: Option<[f32; 4]>) {
        match rgba {
            Some(rgba) => self.slot_clears.insert(id, rgba),
            None => self.slot_clears.remove(&id),
        };
    }

    /// Creates (or replaces) render target `id` of `extent` texels, sampled by
    /// the UI pass as `texture`, drawing a scene with its own framing and
    /// lights, fog off, over `background`. Returns the scene for loading.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a zero or oversized extent or any
    /// allocation failure; [`RenderError::TextureSizeMismatch`] for a
    /// background image that is not `extent`; as [`Scene::new`] and
    /// [`Scene::set_fog`].
    pub fn add_target_scene(
        &mut self,
        id: u32,
        texture: UiTextureId,
        extent: [u32; 2],
        background: TargetBackground<'_>,
        framing: SceneCamera,
        rig: LightRig,
    ) -> Result<&mut Scene, RenderError> {
        let depth = DepthAttachment::new(&self.device)?;
        let mut scene = Scene::new(&self.device, &self.target_subpass, depth, framing, rig)?;
        scene.set_fog(FOG_OFF, [0.0; 4])?;
        let body = new_target(
            &self.device,
            &self.target_subpass,
            extent,
            background,
            TargetContent::Scene(Box::new(scene)),
        )?;
        self.show_target(id, texture, BuiltTarget(body));
        self.target_scene(id).ok_or(RenderError::Vulkan {
            context: "hold a UI render-target scene",
            source: "the target just inserted is missing".into(),
        })
    }

    /// Makes render target `id` a solid colour (straight RGBA, `0..=1`).
    ///
    /// # Errors
    ///
    /// As [`UiViewports::add_target_scene`].
    pub fn set_target_solid(
        &mut self,
        id: u32,
        texture: UiTextureId,
        extent: [u32; 2],
        rgba: [f32; 4],
    ) -> Result<(), RenderError> {
        let built = self
            .target_builder()
            .background(extent, TargetBackground::Colour(rgba))?;
        self.show_target(id, texture, built);
        Ok(())
    }

    /// A builder for targets against this pass's target render pass, to use
    /// on any thread.
    #[must_use]
    pub fn target_builder(&self) -> TargetBuilder {
        TargetBuilder {
            device: self.device.clone(),
            target_subpass: self.target_subpass.clone(),
        }
    }

    /// Makes `built` render target `id` (replacing any), sampled by the UI
    /// pass as `texture`. A built target that was rendered is not rendered
    /// again: it is bound at the next [`UiViewports::prepare_targets`].
    pub fn show_target(&mut self, id: u32, texture: UiTextureId, built: BuiltTarget) {
        self.targets.insert(
            id,
            Target {
                texture,
                bound: false,
                body: built.0,
            },
        );
    }

    /// Takes target `id` out, texels and scene kept, to show again later
    /// under another texture id without rendering. The UI pass keeps the
    /// image under the old id until the caller frees that id.
    pub fn take_target(&mut self, id: u32) -> Option<BuiltTarget> {
        self.targets.remove(&id).map(|t| BuiltTarget(t.body))
    }

    /// Target `id`'s scene, for loading parts and posing it. **Marks the
    /// target for rendering**: a scene is only re-rendered after this.
    pub fn target_scene(&mut self, id: u32) -> Option<&mut Scene> {
        let target = &mut self.targets.get_mut(&id)?.body;
        target.dirty = true;
        match &mut target.content {
            TargetContent::Scene(scene) => Some(scene),
            TargetContent::Solid => None,
        }
    }

    /// The UI texture id target `id` is sampled by.
    #[must_use]
    pub fn target_texture(&self, id: u32) -> Option<UiTextureId> {
        self.targets.get(&id).map(|t| t.texture)
    }

    /// Forgets target `id`; returns whether it was held. The UI pass keeps
    /// the image under its texture id until the caller frees that id.
    pub fn remove_target(&mut self, id: u32) -> bool {
        self.targets.remove(&id).is_some()
    }

    /// Binds every target into `pass` that it does not hold, and renders every
    /// target that is new (and not built rendered) or touched, each in its
    /// own render pass. A re-bound target keeps its texels. The caller tells
    /// [`UiViewports::frame_submitted`] once the frame is submitted; without
    /// it the next call renders them again.
    /// Call **outside** any render pass, after the frame's uploads and before
    /// the UI pass begins, in the command buffer that pass is recorded in.
    ///
    /// # Errors
    ///
    /// As `UiPass::bind_view` and [`Scene::record`]; [`RenderError::Vulkan`]
    /// if a render pass cannot be recorded. On error the caller drops the
    /// command buffer.
    pub fn prepare_targets(
        &mut self,
        pass: &mut UiPass,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    ) -> Result<(), RenderError> {
        for target in self.targets.values_mut() {
            if !target.bound || !pass.has_texture(target.texture) {
                pass.bind_view(target.texture, Arc::clone(&target.body.view))?;
                target.bound = true;
            }
            if target.body.dirty {
                target.body.render(builder)?;
            }
        }
        Ok(())
    }

    /// The frame [`UiViewports::prepare_targets`] recorded into was
    /// submitted: its targets are rendered. A frame that failed ran none of
    /// it.
    pub fn frame_submitted(&mut self) {
        for target in self.targets.values_mut() {
            target.body.dirty = false;
        }
    }

    /// Creates (or replaces) scene `id` with its own framing and lights, fog
    /// off, and returns it for loading.
    ///
    /// # Errors
    ///
    /// As [`Scene::new`] and [`Scene::set_fog`].
    pub fn add_scene(
        &mut self,
        id: u32,
        framing: SceneCamera,
        rig: LightRig,
    ) -> Result<&mut Scene, RenderError> {
        let built = self.scene_builder().scene(framing, rig, |_| Ok(()))?;
        self.show_scene(id, built);
        match self.contents.get_mut(&id) {
            Some(Content::Scene(scene)) => Ok(scene),
            _ => Err(RenderError::Vulkan {
                context: "hold a UI viewport scene",
                source: "the scene just inserted is missing".into(),
            }),
        }
    }

    /// A builder for slot scenes against this pass's subpass, to use on any
    /// thread.
    #[must_use]
    pub fn scene_builder(&self) -> SceneBuilder {
        SceneBuilder {
            device: self.device.clone(),
            subpass: self.subpass.clone(),
        }
    }

    /// Makes `built` slot `id` (replacing any scene there; its clear is kept,
    /// its water dropped).
    pub fn show_scene(&mut self, id: u32, built: BuiltScene) {
        self.waters.remove(&id);
        self.contents.insert(id, Content::Scene(built.0));
        // Built against the UI subpass (`SceneBuilder`).
        if let Some(offscreen) = self.slot_targets.get_mut(&id) {
            offscreen.on_target = false;
        }
    }

    /// Makes `id` a solid-colour dummy scene (straight RGBA, `0..=1`).
    pub fn set_solid(&mut self, id: u32, rgba: [f32; 4]) {
        self.contents.insert(id, Content::Solid(rgba));
    }

    /// Scene `id`, for loading parts and setting its pose.
    pub fn scene(&mut self, id: u32) -> Option<&mut Scene> {
        match self.contents.get_mut(&id) {
            Some(Content::Scene(scene)) => Some(scene),
            _ => None,
        }
    }

    /// Gives scene `id` a water (`None`: none), drawn between its
    /// bands on its camera ([`scene_water`]). Nothing for a slot that holds
    /// no scene.
    ///
    /// # Errors
    ///
    /// As [`crate::water::WaterPass::new`] and its uploads.
    pub fn set_scene_water(
        &mut self,
        id: u32,
        desc: Option<&scene_water::SceneWaterDesc<'_>>,
    ) -> Result<(), RenderError> {
        self.waters.remove(&id);
        let (Some(desc), Some(Content::Scene(scene))) = (desc, self.contents.get(&id)) else {
            return Ok(());
        };
        let water = scene_water::SceneWater::new(&self.device, scene.subpass(), desc)?;
        self.waters.insert(id, water);
        Ok(())
    }

    /// Scene `id`'s water clock, seconds (nothing without water).
    pub fn set_scene_water_time(&mut self, id: u32, seconds: f32) {
        if let Some(water) = self.waters.get_mut(&id) {
            water.set_time(seconds);
        }
    }

    /// Forgets slot `id` and its clear; returns whether it was held.
    pub fn remove(&mut self, id: u32) -> bool {
        self.waters.remove(&id);
        self.slot_clears.remove(&id);
        if let Some(offscreen) = self.slot_targets.get_mut(&id) {
            offscreen.on_target = false;
        }
        self.contents.remove(&id).is_some()
    }

    /// Whether `id` is held.
    #[must_use]
    pub fn contains(&self, id: u32) -> bool {
        self.contents.contains_key(&id)
    }

    /// Records slot `id` into the render pass `builder` has begun on a target
    /// of `extent` pixels. An unknown id draws nothing: the UI behind shows,
    /// as it would around a model.
    ///
    /// # Errors
    ///
    /// As [`Scene::record`], and [`RenderError::Vulkan`] if a clear cannot be
    /// recorded.
    pub fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        id: u32,
        viewport: UiRect,
        clip: UiRect,
    ) -> Result<(), RenderError> {
        let Some(content) = self.contents.get_mut(&id) else {
            return Ok(());
        };
        let Some(slot) = Slot::new(extent, viewport, clip) else {
            return Ok(());
        };
        slot.clear_depth(builder)?;
        if let Some(rgba) = self.slot_clears.get(&id) {
            slot.clear_colour(builder, *rgba)?;
        }
        match content {
            Content::Solid(rgba) => slot.clear_colour(builder, *rgba),
            Content::Scene(scene) => {
                scene.set_viewport_origin(slot.origin);
                let recorded = record_scene(
                    scene,
                    self.waters.get_mut(&id),
                    builder,
                    (slot.origin, slot.size),
                );
                scene.set_viewport_origin([0.0, 0.0]);
                recorded
            }
        }
    }
}

/// Records `segments` in order: UI meshes through `pass`, scene slots through
/// `viewports`. The caller has begun the render pass on a target of `extent`
/// pixels; its subpass is the one both were built against. With no
/// `viewports` (a colour-only pass) this is exactly [`UiPass::record`] per
/// mesh segment.
///
/// # Errors
///
/// As [`UiPass::record`] and [`UiViewports::record`];
/// [`RenderError::NoDepthAttachment`] for a scene slot with no `viewports`; and
/// [`RenderError::Vulkan`] for a scene id that appears twice (see the module
/// docs). Both are refused before anything is recorded. With `twin`, the begun
/// pass's LOAD twin, many meshes break the pass ([`UiPass::record_in`]). A mesh segment is validated as
/// [`UiPass::record`] does, per segment; on any error the caller drops the
/// command buffer.
#[allow(clippy::too_many_lines, reason = "one arm per UI segment kind")]
pub(crate) fn record_segments(
    pass: &UiPass,
    mut viewports: Option<&mut UiViewports>,
    (builder, mut twin): (
        &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        Option<crate::untracked::TwinPhase>,
    ),
    extent: [u32; 2],
    segments: &[UiSegment<'_>],
) -> Result<(), RenderError> {
    let mut seen = BTreeSet::new();
    for segment in segments {
        match segment {
            UiSegment::Meshes(_) | UiSegment::Layer { .. } => {}
            UiSegment::Scene { id, .. } => {
                if viewports.is_none() {
                    return Err(RenderError::NoDepthAttachment);
                }
                if !seen.insert(*id) {
                    return Err(RenderError::Vulkan {
                        context: "record a UI viewport",
                        source: format!("scene {id} appears twice in one frame").into(),
                    });
                }
            }
        }
    }
    for segment in segments {
        match *segment {
            UiSegment::Meshes(meshes) => {
                pass.record_in(builder, extent, meshes, twin.as_mut())?;
            }
            // The layer's texture, premultiplied, texel for
            // pixel ([`UiPass::prepare_layers`] rendered it).
            UiSegment::Layer {
                id,
                origin,
                size,
                clip,
                alpha,
                ..
            } if pass.has_texture(id) => {
                let [x, y] = origin.map(|v| i16::try_from(v).map_or(f32::MAX, f32::from));
                let [w, h] = size.map(|v| u16::try_from(v).map_or(f32::MAX, f32::from));
                let corner = |position, tex_coord| crate::ui::UiVertex {
                    position,
                    tex_coord,
                    color: [alpha; 4],
                };
                let vertices = [
                    corner([x, y], [0.0, 0.0]),
                    corner([x + w, y], [1.0, 0.0]),
                    corner([x + w, y + h], [1.0, 1.0]),
                    corner([x, y + h], [0.0, 1.0]),
                ];
                pass.record(
                    builder,
                    extent,
                    &[crate::ui::UiMesh {
                        texture: id,
                        clip_rect: clip,
                        vertices: &vertices,
                        indices: &[0, 1, 2, 0, 2, 3],
                        blend: crate::ui::UiBlend::Premultiplied,
                    }],
                )?;
            }
            UiSegment::Layer { .. } => {}
            UiSegment::Scene { id, viewport, clip } => {
                let Some(viewports) = viewports.as_deref_mut() else {
                    continue;
                };
                // An offscreen slot's image, opaque, at its
                // place (`UiViewports::prepare_slots`).
                match (
                    viewports.slot_texture(id),
                    Slot::new(extent, viewport, clip),
                ) {
                    (Some(texture), Some(slot)) => {
                        let [x, y] = slot.origin;
                        let [w, h] = slot
                            .size
                            .map(|v| u16::try_from(v).map_or(f32::MAX, f32::from));
                        let corner = |position, tex_coord| crate::ui::UiVertex {
                            position,
                            tex_coord,
                            color: [u8::MAX; 4],
                        };
                        let vertices = [
                            corner([x, y], [0.0, 0.0]),
                            corner([x + w, y], [1.0, 0.0]),
                            corner([x + w, y + h], [1.0, 1.0]),
                            corner([x, y + h], [0.0, 1.0]),
                        ];
                        let shown = UiRect {
                            min: [
                                viewport.min[0].max(clip.min[0]),
                                viewport.min[1].max(clip.min[1]),
                            ],
                            max: [
                                viewport.max[0].min(clip.max[0]),
                                viewport.max[1].min(clip.max[1]),
                            ],
                        };
                        pass.record(
                            builder,
                            extent,
                            &[crate::ui::UiMesh {
                                texture,
                                clip_rect: shown,
                                vertices: &vertices,
                                indices: &[0, 1, 2, 0, 2, 3],
                                blend: crate::ui::UiBlend::Opaque,
                            }],
                        )?;
                    }
                    _ => viewports.record(builder, extent, id, viewport, clip)?,
                }
            }
        }
    }
    Ok(())
}

/// A slot resolved to whole pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Slot {
    /// The rect's top-left, unclamped (may be off the target).
    origin: [f32; 2],
    /// The rect's size, unclamped: the scene's extent and aspect.
    size: [u32; 2],
    /// The rect, clamped to the target.
    rect: Scissor,
    /// `rect ∩ clip`, clamped to the target: where the scene shows.
    shown: Scissor,
}

impl Slot {
    /// `None` when nothing of the slot is visible.
    fn new(extent: [u32; 2], viewport: UiRect, clip: UiRect) -> Option<Self> {
        let rect = viewport.to_scissor(extent);
        let shown = intersect(rect, clip.to_scissor(extent));
        if shown.extent[0] == 0 || shown.extent[1] == 0 {
            return None;
        }
        let size = [
            whole_pixels(viewport.max[0].ceil() - viewport.min[0].floor())?,
            whole_pixels(viewport.max[1].ceil() - viewport.min[1].floor())?,
        ];
        Some(Self {
            origin: [viewport.min[0].floor(), viewport.min[1].floor()],
            size,
            rect,
            shown,
        })
    }

    /// Depth `1.0` where the scene shows, `0.0` on the rest of the rect.
    fn clear_depth(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    ) -> Result<(), RenderError> {
        let hidden = subtract(self.rect, self.shown);
        if !hidden.is_empty() {
            builder
                .clear_attachments(
                    [ClearAttachment::Depth(0.0)].into_iter().collect(),
                    hidden.into_iter().map(clear_rect).collect(),
                )
                .map_err(RenderError::vulkan("mask a UI viewport's clipped depth"))?;
        }
        builder
            .clear_attachments(
                [ClearAttachment::Depth(1.0)].into_iter().collect(),
                [clear_rect(self.shown)].into_iter().collect(),
            )
            .map_err(RenderError::vulkan("clear a UI viewport's depth"))?;
        Ok(())
    }

    /// `rgba` (straight, `0..=1`) where the scene shows.
    fn clear_colour(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        rgba: [f32; 4],
    ) -> Result<(), RenderError> {
        builder
            .clear_attachments(
                [ClearAttachment::Color {
                    color_attachment: 0,
                    clear_value: ClearColorValue::Float(rgba),
                }]
                .into_iter()
                .collect(),
                [clear_rect(self.shown)].into_iter().collect(),
            )
            .map_err(RenderError::vulkan("fill a UI viewport"))?;
        Ok(())
    }
}

/// A target's image, depth and framebuffer of `extent` texels over
/// `background`, drawing `content`; not rendered yet.
fn new_target(
    device: &RenderDevice,
    target_subpass: &Subpass,
    extent: [u32; 2],
    background: TargetBackground<'_>,
    content: TargetContent,
) -> Result<TargetBody, RenderError> {
    let max = device.max_texture_side();
    if extent.iter().any(|&e| e == 0 || e > max) {
        return Err(RenderError::Vulkan {
            context: "size a UI render target",
            source: format!("extent {extent:?} is outside 1..={max}").into(),
        });
    }
    let background = match background {
        TargetBackground::Colour(rgba) => Background::Colour(rgba),
        TargetBackground::Image(texels) => {
            check_rgba8_len(extent[0], extent[1], texels)?;
            Background::Image(crate::host_buffer::staged(
                device.memory_allocator(),
                texels.iter().copied(),
                "stage a UI render target background",
            )?)
        }
    };
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: OFFSCREEN_FORMAT,
            extent: [extent[0], extent[1], 1],
            usage: ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate a UI render target"))?;
    let view = ImageView::new_default(image)
        .map_err(RenderError::vulkan("create a UI render target view"))?;
    let depth = DepthAttachment::new(device)?.view_for(extent)?;
    let framebuffer = Framebuffer::new(
        Arc::clone(target_subpass.render_pass()),
        FramebufferCreateInfo {
            // The render pass's declaration order: colour, then depth.
            attachments: vec![Arc::clone(&view), depth],
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create a UI render target framebuffer"))?;
    Ok(TargetBody {
        extent,
        view,
        framebuffer,
        background,
        content,
        dirty: true,
        #[cfg(test)]
        renders: 0,
    })
}

impl TargetBody {
    /// One render pass on this target: the background, then the scene.
    fn render(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    ) -> Result<(), RenderError> {
        // The colour attachment LOADs: the background image is copied in
        // first, or a colour cleared inside the pass.
        if let Background::Image(texels) = &self.background {
            builder
                .copy_buffer_to_image(CopyBufferToImageInfo::buffer_image(
                    texels.clone(),
                    Arc::clone(self.view.image()),
                ))
                .map_err(RenderError::vulkan("copy a UI render target background"))?;
        }
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    // Colour loads; depth clears to the far plane
                    // (`LESS_OR_EQUAL`).
                    clear_values: vec![None, Some(ClearValue::Depth(1.0))],
                    ..RenderPassBeginInfo::framebuffer(Arc::clone(&self.framebuffer))
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("begin a UI render target pass"))?;
        if let Background::Colour(rgba) = self.background {
            builder
                .clear_attachments(
                    [ClearAttachment::Color {
                        color_attachment: 0,
                        clear_value: ClearColorValue::Float(rgba),
                    }]
                    .into_iter()
                    .collect(),
                    [ClearRect {
                        offset: [0, 0],
                        extent: self.extent,
                        array_layers: 0..1,
                    }]
                    .into_iter()
                    .collect(),
                )
                .map_err(RenderError::vulkan("clear a UI render target"))?;
        }
        if let TargetContent::Scene(scene) = &mut self.content {
            scene.record(builder, self.extent)?;
        }
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end a UI render target pass"))?;
        #[cfg(test)]
        {
            self.renders = self.renders.saturating_add(1);
        }
        Ok(())
    }
}

/// The render pass every mechanism-B target draws in.
fn target_subpass(device: &RenderDevice) -> Result<Subpass, RenderError> {
    let depth_format = DepthAttachment::new(device)?.format();
    let render_pass: Arc<RenderPass> = vulkano::single_pass_renderpass!(
        Arc::clone(device.device()),
        attachments: {
            color: {
                format: OFFSCREEN_FORMAT,
                samples: 1,
                load_op: Load,
                store_op: Store,
            },
            depth: {
                format: depth_format,
                samples: 1,
                load_op: Clear,
                store_op: DontCare,
            },
        },
        pass: { color: [color], depth_stencil: {depth} },
    )
    .map_err(RenderError::vulkan("create the UI render target pass"))?;
    Subpass::from(render_pass, 0).ok_or(RenderError::Vulkan {
        context: "take the UI render target subpass",
        source: "the render pass has no subpass 0".into(),
    })
}

/// A non-negative whole pixel count; `None` for zero, negative or `NaN`.
fn whole_pixels(v: f32) -> Option<u32> {
    if v.is_nan() || v < 1.0 || v > f32::from(u16::MAX) {
        return None;
    }
    // In `1.0 ..= 65535.0` and integral (a difference of floor/ceil values).
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "guarded to 1.0..=65535.0 immediately above"
    )]
    Some(v as u32)
}

fn intersect(a: Scissor, b: Scissor) -> Scissor {
    let x0 = a.offset[0].max(b.offset[0]);
    let y0 = a.offset[1].max(b.offset[1]);
    let x1 = far(a)[0].min(far(b)[0]);
    let y1 = far(a)[1].min(far(b)[1]);
    Scissor {
        offset: [x0, y0],
        extent: [x1.saturating_sub(x0), y1.saturating_sub(y0)],
    }
}

/// The far edges `[x, y]` (saturating: a scissor lies inside a framebuffer).
fn far(s: Scissor) -> [u32; 2] {
    [
        s.offset[0].saturating_add(s.extent[0]),
        s.offset[1].saturating_add(s.extent[1]),
    ]
}

/// `a` minus `b` (with `b` ⊆ `a`) as up to four disjoint bands.
fn subtract(a: Scissor, b: Scissor) -> Vec<Scissor> {
    let [ax, ay] = a.offset;
    let [bx, by] = b.offset;
    let bands = [
        // Above and below, full width.
        ([ax, ay], [a.extent[0], by.saturating_sub(ay)]),
        (
            [ax, far(b)[1]],
            [a.extent[0], far(a)[1].saturating_sub(far(b)[1])],
        ),
        // Left and right, in b's rows.
        ([ax, by], [bx.saturating_sub(ax), b.extent[1]]),
        (
            [far(b)[0], by],
            [far(a)[0].saturating_sub(far(b)[0]), b.extent[1]],
        ),
    ];
    bands
        .into_iter()
        .filter(|(_, extent)| extent[0] > 0 && extent[1] > 0)
        .map(|(offset, extent)| Scissor { offset, extent })
        .collect()
}

fn clear_rect(s: Scissor) -> ClearRect {
    ClearRect {
        offset: s.offset,
        extent: s.extent,
        array_layers: 0..1,
    }
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    reason = "small whole-pixel literals, compared exactly"
)]
mod tests;

/// The UI 3D viewport tests on a real device (`EDEN_REQUIRE_VULKAN=1`
/// turns a missing device into a failure).
#[cfg(test)]
mod gpu;
