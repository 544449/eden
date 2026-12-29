//! OURS, beyond the client: the agents' bars and arrows in a picture of their
//! own while Day and Night finishes the frame.
//!
//! The finish lays the glow of flames and spells, the screen's light, the haze
//! and the grading over the whole picture of the world, so a bar drawn in that
//! picture is washed out. With a finish the same marker pipeline
//! ([`crate::agent_markers`]) draws after the world into a clear picture as
//! large, with as many samples, against the world's own depth: what hides a
//! bar, its edges, its fog and its order are as without a finish.
//! [`crate::render_scale::MarkerOverPass`] lays the picture over the finished
//! frame, before the interface. Both keep to the rectangle the markers cover:
//! the picture is not kept clear past it.
//!
//! The arrow of a click and the rings under what is selected are part of the
//! world: grass and water lie over them. They stay in its picture, and are
//! drawn again into a second one, which tells the finish what keeps its colour
//! ([`KeptColours`]).
//!
//! Source of what keeps its colour: GWToolbox++
//! `Windows/EnvironmentAndLighting/Glow.cpp`, `Shaders/finish_ps.hlsl` (MIT).

use std::sync::Arc;

use vulkano::{
    command_buffer::{
        AutoCommandBufferBuilder, ImageResolve, PrimaryAutoCommandBuffer, RenderPassBeginInfo,
        ResolveImageInfo, SubpassBeginInfo, SubpassEndInfo,
    },
    format::ClearValue,
    image::{Image, ImageCreateInfo, ImageUsage, SampleCount, view::ImageView},
    memory::allocator::AllocationCreateInfo,
    pipeline::graphics::viewport::Scissor,
    render_pass::{Framebuffer, FramebufferCreateInfo},
};

use crate::{
    antialias::{SampleOps, resolving_pass},
    device::RenderDevice,
    error::RenderError,
    terrain::pass::CameraRelative,
};

/// A rectangle of pixels: its first corner and the one past its last.
pub(crate) type Area = [[u32; 2]; 2];

/// How far past their rectangle the markers' picture is cleared: what a pixel
/// laid at its edge takes from, the edge rounded out by a pixel of a frame half
/// as large.
const CLEARED: u32 = 4;

/// `area` with `by` more to each side, inside `extent`.
fn grown([low, high]: Area, by: u32, extent: [u32; 2]) -> Area {
    let high = high.map(|v| v.saturating_add(by));
    [
        low.map(|v| v.saturating_sub(by)),
        [high[0].min(extent[0]), high[1].min(extent[1])],
    ]
}

/// The offset and extent of `area`.
fn sized([low, high]: Area) -> ([u32; 2], [u32; 2]) {
    let size = [
        high[0].saturating_sub(low[0]),
        high[1].saturating_sub(low[1]),
    ];
    (low, size)
}

/// A frame's bars and arrows, for the pass that lays them over it.
#[derive(Debug, Clone)]
pub(crate) struct LaidMarkers {
    /// Their picture at one sample, its colour times its alpha.
    pub(crate) view: Arc<ImageView>,
    /// Where they are in it.
    pub(crate) area: Area,
    /// What the client's post grey multiplies the frame by; 1 with none.
    pub(crate) shade: f32,
}

impl LaidMarkers {
    /// The pixels of a frame of `frame` that the picture shows in.
    pub(crate) fn over(&self, frame: [u32; 2]) -> Scissor {
        let [width, height, _] = self.view.image().extent();
        let [low, high] = self.area;
        // From the picture's pixels to the frame's, rounded out.
        let scaled = |v: [u32; 2], up: bool| {
            let ([x, y], [to_x, to_y]) = (v, frame);
            [(x, to_x, width), (y, to_y, height)].map(|(v, to, of)| {
                let (at, of) = (
                    u64::from(v).saturating_mul(u64::from(to)),
                    u64::from(of.max(1)),
                );
                let more = if up { of.saturating_sub(1) } else { 0 };
                let at = at.saturating_add(more).checked_div(of).unwrap_or(0);
                u32::try_from(at).unwrap_or(u32::MAX)
            })
        };
        let (offset, extent) = sized([scaled(low, false), scaled(high, true)]);
        Scissor { offset, extent }
    }
}

/// What of a frame keeps the colour it was drawn in, for the finish.
#[derive(Debug, Clone)]
pub(crate) struct KeptColours {
    /// How much of each pixel it covers, in alpha.
    pub(crate) view: Arc<ImageView>,
    /// Where it is in the picture, in uv: the first corner and the last.
    pub(crate) within: [f32; 4],
}

impl KeptColours {
    /// Those `area` of `view` holds.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a picture's sides are under 2^16"
    )]
    pub(crate) fn new(view: Arc<ImageView>, [low, high]: Area) -> Self {
        let [width, height, _] = view.image().extent();
        let uv = |[x, y]: [u32; 2]| [x as f32 / width as f32, y as f32 / height as f32];
        let ([left, top], [right, bottom]) = (uv(low), uv(high));
        Self {
            view,
            within: [left, top, right, bottom],
        }
    }
}

/// What the finish of a frame takes from outside the world's picture.
#[derive(Debug, Clone, Default)]
pub(crate) struct Apart {
    /// The bars and arrows, laid over it.
    pub(crate) over: Option<LaidMarkers>,
    /// What it leaves in its colour.
    pub(crate) kept: Option<KeptColours>,
}

/// The pixels of a frame of `extent` that `groups` of points can cover, each
/// the corners of one thing, seen with `camera`; `None`: none is on it.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a frame's sides are under 2^16, and the corners are clamped to them"
)]
pub(crate) fn area_of<G: Iterator<Item = [f32; 3]> + Clone>(
    groups: impl Iterator<Item = G>,
    camera: &CameraRelative,
    extent: [u32; 2],
) -> Option<Area> {
    let [right, up, into, last] = camera.view_proj;
    let [eye_x, eye_y, eye_z] = camera.camera_pos;
    let [width, height] = extent.map(|side| side as f32);
    // The pixel (`agent_markers.vert`); `None`: not before the eye.
    let pixel = |[x, y, z]: [f32; 3]| {
        let axes = [
            (right, x - eye_x),
            (up, y - eye_y),
            (into, z - eye_z),
            (last, 1.0),
        ];
        let [x, y, _, w] = axes.iter().fold([0.0; 4], |sum, (column, by)| {
            let mut column = column.iter();
            sum.map(|sum: f32| sum + column.next().unwrap_or(&0.0) * by)
        });
        let on = |v: f32, side: f32| (v / w).mul_add(0.5, 0.5) * side;
        (w > 0.0).then(|| [on(x, width), on(y, height)])
    };
    let covered = groups.filter_map(|group| {
        let seen = || group.clone().filter_map(pixel);
        let (count, all) = (seen().count(), group.clone().count());
        if count < all {
            // Behind the eye, or past it: that can be anywhere.
            return (count > 0).then_some([[0; 2], extent]);
        }
        let none = ([f32::MAX; 2], [f32::MIN; 2]);
        let (low, high) = seen().fold(none, |([a, b], [c, d]), [x, y]| {
            ([a.min(x), b.min(y)], [c.max(x), d.max(y)])
        });
        // A pixel more: for the card's own rounding, and for what a frame
        // twice as large takes past a marker's edge.
        let on = |[x, y]: [f32; 2], more: f32| {
            [(x, width), (y, height)].map(|(v, side)| (v + more).clamp(0.0, side) as u32)
        };
        let [low, high] = [on(low.map(f32::floor), -1.0), on(high.map(f32::ceil), 1.0)];
        let shows = low.iter().zip(&high).all(|(low, high)| low < high);
        shows.then_some([low, high])
    });
    covered.reduce(both)
}

/// The rectangle round two.
pub(crate) fn both([low, high]: Area, [other_low, other_high]: Area) -> Area {
    let ([left, top], [right, bottom]) = (low, high);
    let ([other_left, other_top], [other_right, other_bottom]) = (other_low, other_high);
    [
        [left.min(other_left), top.min(other_top)],
        [right.max(other_right), bottom.max(other_bottom)],
    ]
}

/// The corners of the box from `min` to `max`.
pub(crate) fn corners_of((min, max): ([f32; 3], [f32; 3])) -> [[f32; 3]; 8] {
    let ([ax, ay, az], [bx, by, bz]) = (min, max);
    [
        [ax, ay, az],
        [bx, ay, az],
        [ax, by, az],
        [bx, by, az],
        [ax, ay, bz],
        [bx, ay, bz],
        [ax, by, bz],
        [bx, by, bz],
    ]
}

/// The picture over one world's depth.
#[derive(Debug)]
pub(crate) struct MarkerLayer {
    /// The world's colour and depth it was made for.
    world: [Arc<ImageView>; 2],
    framebuffer: Arc<Framebuffer>,
    /// The samples it is drawn at; `None` at one.
    samples: Option<Arc<ImageView>>,
    view: Arc<ImageView>,
}

impl MarkerLayer {
    /// The picture for `world`'s colour and depth attachments: the colour's
    /// format, the depth's extent and samples. Each frame's are resolved at
    /// once, so it draws at those of `beside`, another picture over the same
    /// world, where there is one.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pass, image or framebuffer failure.
    pub(crate) fn new(
        device: &RenderDevice,
        world: [&Arc<ImageView>; 2],
        beside: Option<&Self>,
    ) -> Result<Self, RenderError> {
        let [colour, depth] = world;
        let samples = depth.image().samples();
        let image = |samples, usage| {
            let image = Image::new(
                device.memory_allocator(),
                ImageCreateInfo {
                    format: colour.format(),
                    extent: depth.image().extent(),
                    samples,
                    usage,
                    ..Default::default()
                },
                AllocationCreateInfo::default(),
            )
            .map_err(RenderError::vulkan("allocate the marker picture"))?;
            ImageView::new_default(image).map_err(RenderError::vulkan("view the marker picture"))
        };
        let view = image(
            SampleCount::Sample1,
            ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST,
        )?;
        let many = if samples == SampleCount::Sample1 {
            None
        } else if let Some(other) = beside.filter(|other| other.fits(world)) {
            other.samples.clone()
        } else {
            let usage = ImageUsage::COLOR_ATTACHMENT | ImageUsage::TRANSFER_SRC;
            Some(image(samples, usage)?)
        };
        let pass = resolving_pass(
            device,
            (colour.format(), depth.format()),
            samples,
            SampleOps::ColourCleared,
            None,
        )?;
        let framebuffer = Framebuffer::new(
            pass,
            FramebufferCreateInfo {
                attachments: vec![
                    Arc::clone(many.as_ref().unwrap_or(&view)),
                    Arc::clone(depth),
                ],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the marker framebuffer"))?;
        Ok(Self {
            world: world.map(Arc::clone),
            framebuffer,
            samples: many,
            view,
        })
    }

    /// Whether it was made for `world`.
    pub(crate) fn fits(&self, world: [&Arc<ImageView>; 2]) -> bool {
        self.world.each_ref() == world
    }

    /// Records what `draw` draws, all of it inside `area`, outside any render
    /// pass and after the world's, and gives the picture, clear around `area`.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a recording failure, or `draw`'s.
    pub(crate) fn record(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        area: Area,
        draw: impl FnOnce(
            &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        ) -> Result<(), RenderError>,
    ) -> Result<Arc<ImageView>, RenderError> {
        let [width, height, _] = self.view.image().extent();
        let (offset, extent) = sized(grown(area, CLEARED, [width, height]));
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    render_area_offset: offset,
                    render_area_extent: extent,
                    clear_values: vec![Some(ClearValue::Float([0.0; 4])), None],
                    ..RenderPassBeginInfo::framebuffer(Arc::clone(&self.framebuffer))
                },
                SubpassBeginInfo::default(),
            )
            .map_err(RenderError::vulkan("begin the marker pass"))?;
        draw(builder)?;
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the marker pass"))?;
        if let Some(samples) = self.samples.as_ref() {
            let images = [samples.image(), self.view.image()].map(Arc::clone);
            let [from, to] = images;
            let at = [offset[0], offset[1], 0];
            let region = ImageResolve {
                src_subresource: from.subresource_layers(),
                src_offset: at,
                dst_subresource: to.subresource_layers(),
                dst_offset: at,
                extent: [extent[0], extent[1], 1],
                ..Default::default()
            };
            builder
                .resolve_image(ResolveImageInfo {
                    regions: vec![region].into(),
                    ..ResolveImageInfo::images(from, to)
                })
                .map_err(RenderError::vulkan("resolve the marker picture"))?;
        }
        Ok(Arc::clone(&self.view))
    }
}
