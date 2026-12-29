//! The descriptor-set allocator: vulkano's, but a set that ends in a texture
//! array gets a pool of its own, of its own size.
//!
//! vulkano makes a pool for each set layout a thread uses, with room for 32
//! sets at the layout's full size. For a `texture2D[16384]` that is half a
//! million images, and the driver takes about 50 ms to make such a pool and
//! 40 ms to free it. Each new scene paid that for each of its arrays in the
//! frame that first drew it (a scene has an allocator of its own,
//! `RenderDevice::with_own_descriptor_sets`), and again when it went. An array
//! names a few dozen textures and is made again only when they change, so its
//! pool holds that one set and goes with it.

use std::sync::Arc;

use vulkano::{
    Validated, VulkanError,
    descriptor_set::{
        allocator::{
            AllocationHandle, DescriptorSetAlloc, DescriptorSetAllocator,
            StandardDescriptorSetAllocator, StandardDescriptorSetAllocatorCreateInfo,
        },
        layout::{DescriptorSetLayout, DescriptorType},
        pool::{DescriptorPool, DescriptorPoolCreateInfo, DescriptorSetAllocateInfo},
    },
    device::{Device, DeviceOwned},
};

/// vulkano's allocator for the sets of a fixed size; a pool each for the
/// others.
#[derive(Debug)]
pub(crate) struct SetAllocator {
    fixed: StandardDescriptorSetAllocator,
}

impl SetAllocator {
    /// An allocator with no pools yet.
    pub(crate) fn new(device: &Arc<Device>) -> Self {
        Self {
            fixed: StandardDescriptorSetAllocator::new(
                Arc::clone(device),
                StandardDescriptorSetAllocatorCreateInfo::default(),
            ),
        }
    }
}

/// The descriptors one set of `layout` holds with `count` in its last,
/// variable binding, by type. A type without any is left out: a pool takes no
/// zero.
fn pool_sizes(
    layout: &DescriptorSetLayout,
    count: u32,
) -> impl Iterator<Item = (DescriptorType, u32)> {
    let array = layout.bindings().values().next_back();
    let sizes = layout.descriptor_counts().iter();
    sizes
        .map(move |(&kind, &size)| match array {
            Some(array) if array.descriptor_type == kind => {
                let others = size.saturating_sub(array.descriptor_count);
                (kind, others.saturating_add(count))
            }
            _ => (kind, size),
        })
        .filter(|&(_, size)| size > 0)
}

// SAFETY: the device is the one the inner allocator was made on, and every
// pool is made on it.
unsafe impl DeviceOwned for SetAllocator {
    fn device(&self) -> &Arc<Device> {
        self.fixed.device()
    }
}

// SAFETY: a fixed set is vulkano's allocator's, which keeps the trait's
// promises. A variable one is the only set of a pool that lives in its
// allocation, so nothing else is handed the same set or resets its pool.
unsafe impl DescriptorSetAllocator for SetAllocator {
    fn allocate(
        &self,
        layout: &Arc<DescriptorSetLayout>,
        variable_descriptor_count: u32,
    ) -> Result<DescriptorSetAlloc, Validated<VulkanError>> {
        // By the count asked, as `deallocate` can tell it: a variable layout
        // asked for none is vulkano's to serve.
        if variable_descriptor_count == 0 {
            return self.fixed.allocate(layout, 0);
        }
        let pool = DescriptorPool::new(
            Arc::clone(self.device()),
            DescriptorPoolCreateInfo {
                max_sets: 1,
                pool_sizes: pool_sizes(layout, variable_descriptor_count).collect(),
                ..DescriptorPoolCreateInfo::default()
            },
        )?;
        let info = DescriptorSetAllocateInfo {
            variable_descriptor_count,
            ..DescriptorSetAllocateInfo::new(Arc::clone(layout))
        };
        // SAFETY: the pool is new, and has room for exactly this set.
        let inner = unsafe { pool.allocate_descriptor_sets([info]) }?
            .next()
            .ok_or(Validated::Error(VulkanError::OutOfPoolMemory))?;
        Ok(DescriptorSetAlloc {
            inner,
            #[allow(
                clippy::arc_with_non_send_sync,
                reason = "the field's type; `DescriptorSetAlloc` never shares the pool"
            )]
            pool: Arc::new(pool),
            handle: AllocationHandle::null(),
        })
    }

    unsafe fn deallocate(&self, allocation: DescriptorSetAlloc) {
        if allocation.inner.variable_descriptor_count() == 0 {
            // SAFETY: the caller hands back a live allocation of `self`, and
            // one without a variable count is the inner allocator's.
            unsafe { self.fixed.deallocate(allocation) };
        }
        // Else the pool goes with the allocation, and its set with it.
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vulkano::descriptor_set::layout::{
        DescriptorBindingFlags, DescriptorSetLayout, DescriptorSetLayoutBinding,
        DescriptorSetLayoutCreateInfo, DescriptorType,
    };
    use vulkano::shader::ShaderStages;

    use crate::device::RenderDevice;
    use crate::gpu_tests::device_or_skip;

    /// A set layout of a storage buffer, two images and a `texture2D[count]`,
    /// the last of a variable count or not.
    fn textures(device: &RenderDevice, count: u32, variable: bool) -> Arc<DescriptorSetLayout> {
        let binding = |kind, count| DescriptorSetLayoutBinding {
            descriptor_count: count,
            stages: ShaderStages::FRAGMENT,
            ..DescriptorSetLayoutBinding::descriptor_type(kind)
        };
        let mut array = binding(DescriptorType::SampledImage, count);
        if variable {
            array.binding_flags = DescriptorBindingFlags::PARTIALLY_BOUND
                | DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT;
        }
        let bindings = [
            (0, binding(DescriptorType::StorageBuffer, 1)),
            (1, binding(DescriptorType::SampledImage, 2)),
            (2, array),
        ];
        DescriptorSetLayout::new(
            Arc::clone(device.device()),
            DescriptorSetLayoutCreateInfo {
                bindings: bindings.into_iter().collect(),
                ..Default::default()
            },
        )
        .expect("the layout")
    }

    /// A set with a texture array has a pool of its own with room for what it
    /// holds and no more, on the device's allocator and on a scene's own; a
    /// set of a fixed size shares vulkano's pool of 32. All go back.
    ///
    /// Fails with the array's full size left in `pool_sizes`, or every set sent
    /// to `fixed`.
    #[test]
    fn a_texture_array_gets_a_pool_of_its_size() {
        let Some(device) = device_or_skip("the descriptor pools' sizes") else {
            return;
        };
        for device in [device.clone(), device.with_own_descriptor_sets()] {
            let sets = device.descriptor_set_allocator();
            for (count, room, images) in [(3, 1, 2 + 3), (0, 32, (2 + 8) * 32)] {
                let layout = textures(&device, 8, count > 0);
                let made: Vec<_> = (0..3)
                    .map(|_| sets.allocate(&layout, count).expect("a set"))
                    .collect();
                for set in &made {
                    let sizes = set.pool.pool_sizes();
                    assert_eq!(set.pool.max_sets(), room, "{count}");
                    assert_eq!(sizes[&DescriptorType::SampledImage], images, "{count}");
                    assert_eq!(sizes[&DescriptorType::StorageBuffer], room, "{count}");
                }
                for set in made {
                    // SAFETY: made by this allocator above, given back once.
                    unsafe { sets.deallocate(set) };
                }
            }
        }
    }
}
