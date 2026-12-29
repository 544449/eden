//! How large a bindless texture array a device lets a pipeline layout
//! declare.
//!
//! A variable-count array in a set that is not update-after-bind counts its
//! DECLARED size against the device's plain per-stage and per-layout limits
//! (`VUID-VkPipelineLayoutCreateInfo-descriptorType-03016` samplers, `-06939`
//! sampled images, `-03022` resources; `-03028` / `-03033` per layout). A
//! desktop AMD or NVIDIA driver reports limits in the millions; Intel Arc and
//! `SwiftShader` (64 samplers, 200 sampled images per stage) do not, and a
//! fixed 4 096 / 16 384 is refused outright on them. [`array_budget`] is what is left for the array
//! once the layout's other bindings are counted.

use std::sync::Arc;

use vulkano::descriptor_set::layout::DescriptorType;
use vulkano::device::Device;
use vulkano::pipeline::layout::PipelineDescriptorSetLayoutCreateInfo;

/// How many descriptors the array at `(set, binding)` of `info` may declare
/// on `vk`'s device, given every other binding of the layout; `0` when none.
/// Only the limits the array's own type counts against bind it.
pub(crate) fn array_budget(
    vk: &Arc<Device>,
    info: &PipelineDescriptorSetLayoutCreateInfo,
    (set, binding): (usize, u32),
) -> u32 {
    let limits = vk.physical_device().properties();
    let Some(array) = info
        .set_layouts
        .get(set)
        .and_then(|layout| layout.bindings.get(&binding))
    else {
        return 0;
    };
    let kind = Kinds::of(array.descriptor_type);
    let array_stages = array.stages;
    // (stage samplers, stage images, stage resources, set samplers, set images)
    let mut used = [0_u32; 5];
    for (set_index, layout) in info.set_layouts.iter().enumerate() {
        for (&at, held) in &layout.bindings {
            if set_index == set && at == binding {
                continue;
            }
            let other = Kinds::of(held.descriptor_type);
            let shared = held.stages.intersects(array_stages);
            let counts = [
                shared && other.sampler,
                shared && other.image,
                shared && other.resource,
                other.sampler,
                other.image,
            ];
            for (slot, on) in used.iter_mut().zip(counts) {
                if on {
                    *slot = slot.saturating_add(held.descriptor_count);
                }
            }
        }
    }
    let limited = [
        (kind.sampler, limits.max_per_stage_descriptor_samplers),
        (kind.image, limits.max_per_stage_descriptor_sampled_images),
        (kind.resource, limits.max_per_stage_resources),
        (kind.sampler, limits.max_descriptor_set_samplers),
        (kind.image, limits.max_descriptor_set_sampled_images),
    ];
    limited
        .into_iter()
        .zip(used)
        .filter(|((counts, _), _)| *counts)
        .map(|((_, limit), taken)| limit.saturating_sub(taken))
        .min()
        .unwrap_or(u32::MAX)
}

/// Which limit families a descriptor type counts against.
#[derive(Clone, Copy)]
struct Kinds {
    sampler: bool,
    image: bool,
    resource: bool,
}

impl Kinds {
    fn of(kind: DescriptorType) -> Self {
        Self {
            sampler: matches!(
                kind,
                DescriptorType::Sampler | DescriptorType::CombinedImageSampler
            ),
            image: matches!(
                kind,
                DescriptorType::SampledImage
                    | DescriptorType::CombinedImageSampler
                    | DescriptorType::UniformTexelBuffer
            ),
            // `maxPerStageResources` counts every type but a bare sampler.
            resource: kind != DescriptorType::Sampler,
        }
    }
}
