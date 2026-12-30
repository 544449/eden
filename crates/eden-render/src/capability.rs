//! The capability profile: `VK_KHR_portability_subset` treated as a floor.
//!
//! Eden is designed against the
//! **intersection** of desktop Vulkan, `MoltenVK` on Apple silicon and `MoltenVK` on
//! Intel/AMD Macs, and every `VK_FALSE` is a hard constraint, not a fallback
//! path to write later. This module makes that a type.
//!
//! # The shape of vulkano's API
//!
//! In vulkano 0.35.2:
//!
//! * There is **no separate portability feature struct** to query. vulkano
//!   flattens every extension's feature struct into one `DeviceFeatures`, so
//!   the fifteen members of `VkPhysicalDevicePortabilitySubsetFeaturesKHR` are
//!   fifteen `bool` fields alongside `geometry_shader` and the rest.
//! * `khr_portability_subset` does **not** need to be enabled conditionally by
//!   hand at device creation. vulkano enables it itself whenever
//!   `supported_extensions()` reports it (`device/mod.rs`, `Device::new_unchecked`),
//!   which is a Vulkan spec requirement. Doing it explicitly as well is harmless
//!   and [`crate::device`] does, so the intent is visible at the call site
//!   rather than resting on library behaviour.
//!
//! # The trap in reading the features naively
//!
//! vulkano chains `VkPhysicalDevicePortabilitySubsetFeaturesKHR` into the
//! `vkGetPhysicalDeviceFeatures2` query **only when the extension is supported**
//! (verified in the generated `features.rs`). On a fully conformant desktop GPU
//! the struct is never queried, so all fifteen fields read back `false`.
//!
//! Reading those as hard constraints would classify an Intel Arc or an RTX as
//! lacking triangle fans, events and mutable comparison samplers, all of which
//! are core Vulkan 1.0 and unconditionally present on it. The rule is about
//! *portability subset devices*: absence of the extension means full
//! conformance, not universal absence. [`CapabilityProfile::probe`] gates on
//! the extension for exactly this reason.
//!
//! # How the floor is used
//!
//! [`CapabilityProfile::floor`] is the design-time profile: **nothing** in the
//! portability set may be assumed. Eden has no Mac to measure, so inventing
//! `MoltenVK`'s fifteen answers would be fabrication; assuming all fifteen absent
//! is both honest and stricter than any real device, which is what a floor is
//! for. Renderer code that wants one of them calls
//! [`CapabilityProfile::require`] against the *probed* profile, a deliberate
//! desktop-only opt-in behind an explicit check.

use std::fmt;

use vulkano::device::{DeviceFeatures, physical::PhysicalDevice};

use crate::error::RenderError;

/// A capability that exists only as a question on portability-subset devices.
///
/// The fifteen members of `VkPhysicalDevicePortabilitySubsetFeaturesKHR`,
/// copied from the Vulkan registry (`vk.xml`, shipped inside vulkano
/// 0.35.2) and matched against the field names vulkano generates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum PortabilityCapability {
    /// `VK_BLEND_FACTOR_CONSTANT_ALPHA` and its inverse are usable.
    ConstantAlphaColorBlendFactors,
    /// `VkEvent` is usable.
    Events,
    /// An image view may reinterpret its image's format.
    ImageViewFormatReinterpretation,
    /// An image view may carry a non-identity component swizzle.
    ImageViewFormatSwizzle,
    /// A 2D image view may be created over a slice of a 3D image.
    ImageView2dOn3dImage,
    /// A multisampled image may have more than one array layer.
    MultisampleArrayImage,
    /// A sampler with a compare op may be used with a mutable descriptor.
    MutableComparisonSamplers,
    /// `VK_POLYGON_MODE_POINT` is usable.
    PointPolygons,
    /// A sampler may set a non-zero mip LOD bias.
    SamplerMipLodBias,
    /// Front and back stencil compare masks may differ.
    SeparateStencilMaskRef,
    /// `SampleRateShading` interpolation functions are usable in shaders.
    ShaderSampleRateInterpolationFunctions,
    /// Isoline tessellation is usable.
    TessellationIsolines,
    /// Point-mode tessellation is usable.
    TessellationPointMode,
    /// `VK_PRIMITIVE_TOPOLOGY_TRIANGLE_FAN` is usable.
    TriangleFans,
    /// A vertex attribute may be fetched from beyond the binding's stride.
    VertexAttributeAccessBeyondStride,
}

impl PortabilityCapability {
    /// Every capability in the set, in registry order.
    pub const ALL: [Self; 15] = [
        Self::ConstantAlphaColorBlendFactors,
        Self::Events,
        Self::ImageViewFormatReinterpretation,
        Self::ImageViewFormatSwizzle,
        Self::ImageView2dOn3dImage,
        Self::MultisampleArrayImage,
        Self::MutableComparisonSamplers,
        Self::PointPolygons,
        Self::SamplerMipLodBias,
        Self::SeparateStencilMaskRef,
        Self::ShaderSampleRateInterpolationFunctions,
        Self::TessellationIsolines,
        Self::TessellationPointMode,
        Self::TriangleFans,
        Self::VertexAttributeAccessBeyondStride,
    ];

    /// The Vulkan registry name, for messages that must match the spec.
    #[must_use]
    pub const fn vulkan_name(self) -> &'static str {
        match self {
            Self::ConstantAlphaColorBlendFactors => "constantAlphaColorBlendFactors",
            Self::Events => "events",
            Self::ImageViewFormatReinterpretation => "imageViewFormatReinterpretation",
            Self::ImageViewFormatSwizzle => "imageViewFormatSwizzle",
            Self::ImageView2dOn3dImage => "imageView2DOn3DImage",
            Self::MultisampleArrayImage => "multisampleArrayImage",
            Self::MutableComparisonSamplers => "mutableComparisonSamplers",
            Self::PointPolygons => "pointPolygons",
            Self::SamplerMipLodBias => "samplerMipLodBias",
            Self::SeparateStencilMaskRef => "separateStencilMaskRef",
            Self::ShaderSampleRateInterpolationFunctions => {
                "shaderSampleRateInterpolationFunctions"
            }
            Self::TessellationIsolines => "tessellationIsolines",
            Self::TessellationPointMode => "tessellationPointMode",
            Self::TriangleFans => "triangleFans",
            Self::VertexAttributeAccessBeyondStride => "vertexAttributeAccessBeyondStride",
        }
    }

    /// Reads this capability out of vulkano's flattened feature struct.
    fn read(self, features: &DeviceFeatures) -> bool {
        match self {
            Self::ConstantAlphaColorBlendFactors => features.constant_alpha_color_blend_factors,
            Self::Events => features.events,
            Self::ImageViewFormatReinterpretation => features.image_view_format_reinterpretation,
            Self::ImageViewFormatSwizzle => features.image_view_format_swizzle,
            // vulkano's name-mangler splits the digits: `image_view2_d_on3_d_image`.
            Self::ImageView2dOn3dImage => features.image_view2_d_on3_d_image,
            Self::MultisampleArrayImage => features.multisample_array_image,
            Self::MutableComparisonSamplers => features.mutable_comparison_samplers,
            Self::PointPolygons => features.point_polygons,
            Self::SamplerMipLodBias => features.sampler_mip_lod_bias,
            Self::SeparateStencilMaskRef => features.separate_stencil_mask_ref,
            Self::ShaderSampleRateInterpolationFunctions => {
                features.shader_sample_rate_interpolation_functions
            }
            Self::TessellationIsolines => features.tessellation_isolines,
            Self::TessellationPointMode => features.tessellation_point_mode,
            Self::TriangleFans => features.triangle_fans,
            Self::VertexAttributeAccessBeyondStride => {
                features.vertex_attribute_access_beyond_stride
            }
        }
    }
}

/// The portability features among `supported`, to enable at device creation: on a
/// portability-subset device one that is offered but not enabled may not be used (the
/// shadow map's comparison sampler needs `mutableComparisonSamplers`). Empty on a fully
/// conformant device, which reports none of them and needs none.
pub(crate) fn offered(supported: &DeviceFeatures) -> DeviceFeatures {
    portability_set().intersection(supported)
}

/// The fifteen features of [`PortabilityCapability::ALL`].
const fn portability_set() -> DeviceFeatures {
    DeviceFeatures {
        constant_alpha_color_blend_factors: true,
        events: true,
        image_view_format_reinterpretation: true,
        image_view_format_swizzle: true,
        image_view2_d_on3_d_image: true,
        multisample_array_image: true,
        mutable_comparison_samplers: true,
        point_polygons: true,
        sampler_mip_lod_bias: true,
        separate_stencil_mask_ref: true,
        shader_sample_rate_interpolation_functions: true,
        tessellation_isolines: true,
        tessellation_point_mode: true,
        triangle_fans: true,
        vertex_attribute_access_beyond_stride: true,
        ..DeviceFeatures::empty()
    }
}

impl fmt::Display for PortabilityCapability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.vulkan_name())
    }
}

/// What a device is allowed to be asked for.
///
/// Construct with [`CapabilityProfile::probe`] for a real device, or
/// [`CapabilityProfile::floor`] for the design-time floor that assumes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityProfile {
    /// Which capabilities are present. Indexed by position in
    /// [`PortabilityCapability::ALL`], so it cannot drift from that list.
    present: [bool; 15],
    /// Whether the device advertised `khr_portability_subset`.
    portability_subset: bool,
}

impl CapabilityProfile {
    /// The design-time floor: no portability capability may be assumed present.
    ///
    /// Renderer code is written against this. Anything beyond it is a
    /// deliberate opt-in checked against a probed profile.
    #[must_use]
    pub const fn floor() -> Self {
        Self {
            present: [false; 15],
            portability_subset: true,
        }
    }

    /// Reads the profile a real physical device offers.
    ///
    /// When the device does **not** advertise `khr_portability_subset` it is a
    /// fully conformant Vulkan implementation and every capability in the set
    /// is present unconditionally -- see the module docs for why reading the
    /// feature fields directly would say the opposite.
    #[must_use]
    pub fn probe(physical_device: &PhysicalDevice) -> Self {
        let portability_subset = physical_device
            .supported_extensions()
            .khr_portability_subset;
        if !portability_subset {
            return Self {
                present: [true; 15],
                portability_subset: false,
            };
        }

        let features = physical_device.supported_features();
        let mut present = [false; 15];
        for (slot, capability) in present.iter_mut().zip(PortabilityCapability::ALL) {
            *slot = capability.read(features);
        }
        Self {
            present,
            portability_subset,
        }
    }

    /// Whether the device advertised `VK_KHR_portability_subset`.
    ///
    /// True for `MoltenVK`, and for [`CapabilityProfile::floor`], which models the
    /// most constrained portability device Eden is willing to run on.
    #[must_use]
    pub const fn is_portability_subset(&self) -> bool {
        self.portability_subset
    }

    /// Whether `capability` may be used.
    #[must_use]
    pub fn supports(&self, capability: PortabilityCapability) -> bool {
        PortabilityCapability::ALL
            .iter()
            .position(|c| *c == capability)
            .and_then(|i| self.present.get(i).copied())
            .unwrap_or(false)
    }

    /// Every capability this profile lacks.
    #[must_use]
    pub fn absent(&self) -> Vec<PortabilityCapability> {
        PortabilityCapability::ALL
            .into_iter()
            .filter(|c| !self.supports(*c))
            .collect()
    }

    /// The explicit opt-in check.
    ///
    /// # Errors
    ///
    /// [`RenderError::BelowCapabilityFloor`] if any requested capability is
    /// absent. `device` names the device in the message, since the caller has
    /// it and this type deliberately does not hold a name it would have to keep
    /// in sync.
    pub fn require(
        &self,
        device: &str,
        capabilities: &[PortabilityCapability],
    ) -> Result<(), RenderError> {
        let missing: Vec<&str> = capabilities
            .iter()
            .filter(|c| !self.supports(**c))
            .map(|c| c.vulkan_name())
            .collect();

        if missing.is_empty() {
            Ok(())
        } else {
            Err(RenderError::BelowCapabilityFloor {
                device: device.to_owned(),
                missing: missing.join(", "),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CapabilityProfile, DeviceFeatures, PortabilityCapability, offered, portability_set,
    };

    #[test]
    fn all_lists_every_capability_exactly_once() {
        let mut sorted = PortabilityCapability::ALL;
        sorted.sort_unstable();
        let mut deduped = sorted.to_vec();
        deduped.dedup();
        assert_eq!(deduped.len(), PortabilityCapability::ALL.len());
    }

    #[test]
    fn floor_grants_nothing() {
        let floor = CapabilityProfile::floor();
        assert_eq!(floor.absent().len(), PortabilityCapability::ALL.len());
        for capability in PortabilityCapability::ALL {
            assert!(
                !floor.supports(capability),
                "{capability} leaked into the floor"
            );
        }
        assert!(floor.is_portability_subset());
    }

    /// Every portability feature a device offers is enabled, and nothing else.
    /// Catches a capability [`CapabilityProfile::probe`] reports usable while the device
    /// was made without it (a Mac's shadow map then fails at map load).
    #[test]
    fn every_offered_portability_feature_is_enabled() {
        let every = offered(&DeviceFeatures {
            geometry_shader: true,
            ..portability_set()
        });
        for capability in PortabilityCapability::ALL {
            assert!(capability.read(&every), "{capability} is not enabled");
        }
        assert!(!every.geometry_shader, "a feature outside the set");
        let one = DeviceFeatures {
            mutable_comparison_samplers: true,
            geometry_shader: true,
            ..DeviceFeatures::empty()
        };
        assert_eq!(
            offered(&one),
            DeviceFeatures {
                mutable_comparison_samplers: true,
                ..DeviceFeatures::empty()
            }
        );
    }

    #[test]
    fn require_names_every_missing_capability() {
        let floor = CapabilityProfile::floor();
        let err = floor
            .require(
                "test",
                &[
                    PortabilityCapability::TriangleFans,
                    PortabilityCapability::SamplerMipLodBias,
                ],
            )
            .expect_err("the floor grants nothing, so this must fail");
        let text = err.to_string();
        assert!(text.contains("triangleFans"), "{text}");
        assert!(text.contains("samplerMipLodBias"), "{text}");
    }
}
