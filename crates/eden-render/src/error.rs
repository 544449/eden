//! The renderer's domain error.
//!
//! vulkano returns a different error type from almost every call --
//! `LoadingError`, `Validated<VulkanError>`, `Box<ValidationError>`,
//! `FromWindowError`, `AllocateBufferError` and more. Reflecting each of those
//! as its own variant would put vulkano's error taxonomy into Eden's public API
//! and make every vulkano release a breaking change here, which is exactly what
//! `eden-render` exists to prevent.
//!
//! So the failures Eden can *act on* get named variants, and everything else
//! collapses into [`RenderError::Vulkan`], which keeps the underlying error as
//! an opaque `source` for diagnostics. A caller can log the chain; it cannot
//! branch on vulkano's types.

use std::error::Error as StdError;

use thiserror::Error;

/// Something the renderer could not do.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum RenderError {
    /// The Vulkan loader itself is missing or unusable.
    ///
    /// Distinct from [`RenderError::NoPhysicalDevice`] on purpose: no loader
    /// means no driver is installed at all, whereas no physical device means
    /// the loader is present and reports nothing usable. Conflating them is
    /// what makes the macOS portability failure so confusing to diagnose.
    #[error("the Vulkan loader is unavailable; no Vulkan driver appears to be installed")]
    Loader(#[source] vulkano::LoadingError),

    /// The loader works but enumerated no physical device.
    ///
    /// On macOS this is the symptom of failing to enable
    /// `VK_KHR_portability_enumeration`; [`crate::instance`] always enables it,
    /// so reaching this variant means the machine really has no Vulkan device.
    #[error("no Vulkan physical device is available")]
    NoPhysicalDevice,

    /// No physical device offered a queue family meeting the requirement.
    #[error("no Vulkan device has a queue family supporting {0}")]
    NoQueueFamily(&'static str),

    /// The chosen device does not meet Eden's capability floor.
    ///
    /// See [`crate::capability`]: a `VK_FALSE` in the portability subset is a
    /// hard constraint, not a fallback to write later.
    #[error("device `{device}` is below the capability floor: {missing}")]
    BelowCapabilityFloor {
        /// The device that was rejected.
        device: String,
        /// A comma-separated list of the capabilities it lacks.
        missing: String,
    },

    /// The surface offered no format or present mode the renderer can use.
    #[error("the window surface exposes no usable {0}")]
    UnusableSurface(&'static str),

    /// A mesh handed to a pass was internally inconsistent.
    ///
    /// Indices are dereferenced by the GPU with no bounds check of its own, so
    /// an out-of-range index is undefined behaviour rather than a wrong
    /// picture. [`crate::ui`] validates before recording and returns this.
    #[error("mesh index {index} is out of range for {vertex_count} vertices")]
    MeshIndexOutOfRange {
        /// The offending index value.
        index: u32,
        /// How many vertices the mesh actually has.
        vertex_count: u32,
    },

    /// No depth-only format on this device supports being a depth attachment.
    ///
    /// **Unreachable per the Vulkan specification**, which makes
    /// `D16_UNORM` mandatory for `DEPTH_STENCIL_ATTACHMENT` with optimal
    /// tiling — and that is exactly why it is spelled. The alternative,
    /// returning `D16_UNORM` unconditionally, converts a spec violation into
    /// an opaque `vkCreateImage` failure inside the target constructor, where
    /// the diagnostic says *"allocate the depth image"* and not **why**.
    #[error(
        "device `{device}` supports none of D32_SFLOAT, X8_D24_UNORM_PACK32, D16_UNORM as a \
         depth attachment with optimal tiling"
    )]
    NoDepthFormat {
        /// The device that was asked.
        device: String,
    },

    /// A mesh declared an index width the renderer has no path for.
    ///
    /// Refused rather than adapted: `2` is the width of every geoset in the
    /// format, and inventing a 32-bit path for a value the format cannot
    /// produce is speculative.
    #[error("index width {width} is unsupported; only 16-bit indices are bound")]
    UnsupportedIndexWidth {
        /// The width the descriptor declared, in bytes.
        width: u8,
    },

    /// A mesh's vertex layout puts an attribute past the end of a vertex.
    ///
    /// Asserted at pipeline creation rather than assumed, because the
    /// alternative is a driver validation message about
    /// `vertexAttributeAccessBeyondStride` — a portability capability
    /// [`CapabilityProfile::floor`](crate::CapabilityProfile) does not grant.
    #[error("vertex attribute at offset {offset} + 12 bytes does not fit stride {stride}")]
    AttributePastStride {
        /// The attribute's byte offset within a vertex.
        offset: u16,
        /// The vertex stride the descriptor declared.
        stride: u16,
    },

    /// A mesh descriptor describes nothing to draw.
    ///
    /// Refused rather than passed on, because vulkano **panics** on a
    /// zero-length buffer — `Buffer::new_unsized`'s own docs say *"Panics if
    /// `len` is zero"* — and a panic is the wrong answer to *"what happens on
    /// malformed input?"* even where today's callers cannot produce one. It
    /// is reachable from the format: an LOD whose index count is `0` yields
    /// an empty `Geoset::lod_range`.
    #[error("the mesh descriptor claims no {what}, so there is nothing to draw")]
    EmptyMesh {
        /// `"vertices"` or `"indices"`.
        what: &'static str,
    },

    /// A mesh's byte slice is shorter than its descriptor claims.
    ///
    /// The other half of the `draw_indexed` soundness argument, and the half
    /// a bounds-checked index does not give: an in-range index still reads
    /// past the end of a vertex block that is too short for
    /// `vertex_count * stride`.
    #[error("the mesh's {what} are {actual} bytes, but the descriptor needs {expected}")]
    MeshBufferTooSmall {
        /// `"vertices"` or `"indices"`.
        what: &'static str,
        /// Bytes the descriptor implies.
        expected: usize,
        /// Bytes actually supplied.
        actual: usize,
    },

    /// A UI texture was drawn with before it was uploaded.
    #[error("UI texture {0} has not been uploaded")]
    UnknownUiTexture(u64),

    /// A texture upload's pixel buffer does not match the extent it claims.
    #[error("texture upload claims {width}x{height} RGBA8 ({expected} bytes) but carries {actual}")]
    TextureSizeMismatch {
        /// Claimed width in texels.
        width: u32,
        /// Claimed height in texels.
        height: u32,
        /// Bytes the claimed extent implies.
        expected: usize,
        /// Bytes actually supplied.
        actual: usize,
    },

    /// Terrain was loaded into a window whose render pass has no depth
    /// attachment.
    ///
    /// A named variant rather than a [`RenderError::Vulkan`], by this file's
    /// own rule: **nothing failed on the device.** The caller built the window
    /// with the colour-only constructor and then asked for a depth-testing
    /// pipeline, which is a precondition on the caller's own choice and is
    /// refused here rather than deferred to a pipeline-creation validation
    /// error that names neither the cause nor the fix.
    ///
    /// The fix is the constructor: build the window with a 3D pass.
    #[error(
        "this window's render pass has no depth attachment, so depth-testing terrain cannot be drawn into it -- build the window with a 3D pass"
    )]
    NoDepthAttachment,

    /// A lightmap bake was handed a chunk of the wrong size.
    ///
    /// Named rather than folded into a generic "bad input" because the two
    /// lengths are fixed constants and reporting both is what distinguishes
    /// the two ways a caller gets here: a `corners` slice built from the
    /// unbordered grid is `32 * 32` where `33 * 33` is wanted, and a `shadow`
    /// slice taken from the wrong tag is any length at all.
    ///
    /// Refused rather than clamped, deliberately. A short `corners` clamped to
    /// the last row bakes a plate whose far edge repeats, and a repeated edge
    /// on a lightmap looks exactly like terrain that happens to be evenly lit.
    #[error(
        "lightmap bake wants {expected_corners} corner bytes and {expected_shadow} shadow bytes, got {corners} and {shadow}"
    )]
    LightmapExtent {
        /// Intensity bytes supplied.
        corners: usize,
        /// Shadow bytes supplied.
        shadow: usize,
        /// What a chunk's bordered corner grid is: `33 * 33`.
        expected_corners: usize,
        /// What tag 7's per-block shadow record is: `32 * 32 / 8`.
        expected_shadow: usize,
    },

    /// The scene's camera could not be derived from its subject and framing.
    ///
    /// A named variant rather than a [`RenderError::Vulkan`] because nothing
    /// failed on the device: the bounding box, the up axis, the eye axis or
    /// the field of view do not describe a camera, and all four are the
    /// caller's inputs. Collapsing it into `Vulkan` would report a caller's
    /// arithmetic as a driver failure.
    #[error("the scene camera cannot be framed")]
    Framing(
        /// Which part of the framing was unusable.
        #[source]
        crate::camera::ProjectionError,
    ),

    /// A vulkano call failed. `context` names the operation, not the cause.
    #[error("{context} failed")]
    Vulkan {
        /// What the renderer was trying to do, in the imperative.
        context: &'static str,
        /// vulkano's own error, kept for the diagnostic chain only.
        #[source]
        source: Box<dyn StdError + Send + Sync + 'static>,
    },
}

impl RenderError {
    /// Returns a closure that tags any vulkano error with `context`.
    ///
    /// Written as a combinator so call sites read
    /// `.map_err(RenderError::vulkan("create the swapchain"))?` rather than
    /// growing a `match` per call.
    pub(crate) fn vulkan<E>(context: &'static str) -> impl FnOnce(E) -> Self
    where
        E: StdError + Send + Sync + 'static,
    {
        move |source| Self::Vulkan {
            context,
            source: Box::new(source),
        }
    }

    /// A lost device, for a caller that knows of the loss without a new
    /// answer from the driver (`crate::frame_gate`).
    #[must_use]
    pub fn device_lost(context: &'static str) -> Self {
        Self::vulkan(context)(vulkano::VulkanError::DeviceLost)
    }

    /// Whether the device or the window's surface is gone
    /// (`VK_ERROR_DEVICE_LOST`, `VK_ERROR_SURFACE_LOST_KHR`): nothing on it
    /// works again, and the host must build a new renderer (a
    /// GPU reset under alt-tab can cause it).
    #[must_use]
    pub fn is_device_lost(&self) -> bool {
        use vulkano::{Validated, VulkanError};
        let lost = |error: &VulkanError| {
            matches!(error, VulkanError::DeviceLost | VulkanError::SurfaceLost)
        };
        let Self::Vulkan { source, .. } = self else {
            return false;
        };
        let mut next: Option<&(dyn StdError + 'static)> = Some(source.as_ref());
        while let Some(error) = next {
            if error.downcast_ref::<VulkanError>().is_some_and(lost) {
                return true;
            }
            if let Some(Validated::Error(vk)) = error.downcast_ref::<Validated<VulkanError>>()
                && lost(vk)
            {
                return true;
            }
            next = error.source();
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use vulkano::{Validated, VulkanError};

    use super::RenderError;

    /// A lost device or surface, bare or `Validated`, is told from any other
    /// failure. Fails on a `false` answer, under which the host never rebuilds.
    #[test]
    fn a_lost_device_is_told_from_other_failures() {
        let wait = RenderError::vulkan("wait for the presented frame");
        assert!(wait(VulkanError::DeviceLost).is_device_lost());
        let acquire = RenderError::vulkan("acquire the next swapchain image");
        assert!(acquire(Validated::Error(VulkanError::SurfaceLost)).is_device_lost());
        let other = RenderError::vulkan("allocate");
        assert!(!other(VulkanError::OutOfDeviceMemory).is_device_lost());
        assert!(RenderError::device_lost("wait").is_device_lost());
        assert!(!RenderError::NoDepthAttachment.is_device_lost());
    }
}
