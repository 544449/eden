//! The device's memory: how large the blocks are that it is taken in, and what
//! taking and freeing them has cost.
//!
//! vulkano hands out parts of blocks it asks the driver for. Memory the host
//! can write is mapped whole with its block, and a driver may take most of a
//! second to give 256 MiB of the card's memory that way: the first buffer
//! that finds no room holds its frame that long. Such memory is taken in small
//! blocks ([`HOST_VISIBLE_BLOCK`]); what only the card sees stays in large
//! ones, which cost next to nothing.
//!
//! A block stays until the device goes. An allocation of more than half a
//! block gets memory of its own, freed with it.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use vulkano::{
    DeviceSize, VulkanObject,
    device::{Device, DeviceOwned},
    memory::{
        DedicatedAllocation, ExternalMemoryHandleTypes, MemoryPropertyFlags, MemoryRequirements,
        allocator::{
            AllocationCreateInfo, AllocationType, DeviceLayout, GenericMemoryAllocatorCreateInfo,
            MemoryAlloc, MemoryAllocator, MemoryAllocatorError, MemoryTypeFilter,
            StandardMemoryAllocator,
        },
    },
};

/// A block of memory the host can write.
const HOST_VISIBLE_BLOCK: DeviceSize = 16 << 20;
/// A block of memory only the card sees, in a large heap and in a small one
/// (vulkano's own sizes).
const CARD_BLOCK: DeviceSize = 256 << 20;
const SMALL_HEAP_CARD_BLOCK: DeviceSize = 64 << 20;
/// From here on a heap is a large one.
const LARGE_HEAP: DeviceSize = 1 << 30;

/// Memory types nothing is taken from unasked (vulkano's own choice).
const LEFT_OUT: MemoryPropertyFlags = MemoryPropertyFlags::LAZILY_ALLOCATED
    .union(MemoryPropertyFlags::PROTECTED)
    .union(MemoryPropertyFlags::DEVICE_COHERENT)
    .union(MemoryPropertyFlags::RDMA_CAPABLE);

/// The block size of a memory type with `flags` in a heap of `heap` bytes.
const fn block_size(flags: MemoryPropertyFlags, heap: DeviceSize) -> DeviceSize {
    if flags.intersects(MemoryPropertyFlags::HOST_VISIBLE) {
        HOST_VISIBLE_BLOCK
    } else if heap >= LARGE_HEAP {
        CARD_BLOCK
    } else {
        SMALL_HEAP_CARD_BLOCK
    }
}

/// What the device's memory has cost so far: the blocks and the allocations
/// with memory of their own. Monotonic: a frame report takes the difference
/// between two reads ([`MemoryStats::since`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemoryStats {
    /// How often memory was taken from the driver.
    pub taken: u64,
    /// The bytes taken.
    pub taken_bytes: u64,
    /// How often memory was given back.
    pub freed: u64,
    /// The bytes given back.
    pub freed_bytes: u64,
    /// Wall time of both, on whichever thread.
    pub took: Duration,
}

impl MemoryStats {
    /// What came to pass since `before`.
    #[must_use]
    pub const fn since(self, before: Self) -> Self {
        Self {
            taken: self.taken.saturating_sub(before.taken),
            taken_bytes: self.taken_bytes.saturating_sub(before.taken_bytes),
            freed: self.freed.saturating_sub(before.freed),
            freed_bytes: self.freed_bytes.saturating_sub(before.freed_bytes),
            took: self.took.saturating_sub(before.took),
        }
    }
}

/// vulkano's allocator with Eden's block sizes, counting.
#[derive(Debug)]
pub(crate) struct DeviceMemoryAllocator {
    inner: StandardMemoryAllocator,
    /// The blocks seen so far. None is freed before `inner`, so a handle here
    /// is never another memory's.
    blocks: Mutex<HashSet<ash::vk::DeviceMemory>>,
    taken: AtomicU64,
    taken_bytes: AtomicU64,
    freed: AtomicU64,
    freed_bytes: AtomicU64,
    micros: AtomicU64,
}

impl DeviceMemoryAllocator {
    pub(crate) fn new(device: &Arc<Device>) -> Self {
        let properties = device.physical_device().memory_properties();
        let mut memory_type_bits = 0;
        let mut block_sizes = Vec::with_capacity(properties.memory_types.len());
        for (bit, memory_type) in (0..u32::BITS).zip(&properties.memory_types) {
            let flags = memory_type.property_flags;
            if !flags.intersects(LEFT_OUT) {
                memory_type_bits |= 1 << bit;
            }
            let heap = usize::try_from(memory_type.heap_index)
                .ok()
                .and_then(|heap| properties.memory_heaps.get(heap));
            block_sizes.push(block_size(flags, heap.map_or(0, |heap| heap.size)));
        }
        let inner = StandardMemoryAllocator::new(
            Arc::clone(device),
            GenericMemoryAllocatorCreateInfo {
                block_sizes: &block_sizes,
                memory_type_bits,
                ..Default::default()
            },
        );
        Self {
            inner,
            blocks: Mutex::default(),
            taken: AtomicU64::new(0),
            taken_bytes: AtomicU64::new(0),
            freed: AtomicU64::new(0),
            freed_bytes: AtomicU64::new(0),
            micros: AtomicU64::new(0),
        }
    }

    /// The counters so far.
    pub(crate) fn stats(&self) -> MemoryStats {
        let read = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        MemoryStats {
            taken: read(&self.taken),
            taken_bytes: read(&self.taken_bytes),
            freed: read(&self.freed),
            freed_bytes: read(&self.freed_bytes),
            took: Duration::from_micros(read(&self.micros)),
        }
    }

    /// Counts what `made`, asked for at `began`, took from the driver.
    fn count(
        &self,
        began: Instant,
        made: Result<MemoryAlloc, MemoryAllocatorError>,
    ) -> Result<MemoryAlloc, MemoryAllocatorError> {
        let took = began.elapsed();
        let made = made?;
        let memory = &made.device_memory;
        let new = made.suballocation.is_none()
            || self
                .blocks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(memory.handle());
        if new {
            Self::add([&self.taken, &self.taken_bytes], memory.allocation_size());
            self.add_time(took);
        }
        Ok(made)
    }

    fn add([count, bytes]: [&AtomicU64; 2], size: DeviceSize) {
        count.fetch_add(1, Ordering::Relaxed);
        bytes.fetch_add(size, Ordering::Relaxed);
    }

    fn add_time(&self, took: Duration) {
        let micros = u64::try_from(took.as_micros()).unwrap_or(u64::MAX);
        self.micros.fetch_add(micros, Ordering::Relaxed);
    }
}

// SAFETY: the device is the inner allocator's.
unsafe impl DeviceOwned for DeviceMemoryAllocator {
    fn device(&self) -> &Arc<Device> {
        self.inner.device()
    }
}

// SAFETY: every allocation is the inner allocator's, handed on unchanged, and
// goes back to it; `inner` lives as long as `self`.
unsafe impl MemoryAllocator for DeviceMemoryAllocator {
    fn find_memory_type_index(
        &self,
        memory_type_bits: u32,
        filter: MemoryTypeFilter,
    ) -> Option<u32> {
        self.inner.find_memory_type_index(memory_type_bits, filter)
    }

    fn allocate_from_type(
        &self,
        memory_type_index: u32,
        layout: DeviceLayout,
        allocation_type: AllocationType,
        never_allocate: bool,
    ) -> Result<MemoryAlloc, MemoryAllocatorError> {
        let began = Instant::now();
        let made = self.inner.allocate_from_type(
            memory_type_index,
            layout,
            allocation_type,
            never_allocate,
        );
        self.count(began, made)
    }

    fn allocate(
        &self,
        requirements: MemoryRequirements,
        allocation_type: AllocationType,
        create_info: AllocationCreateInfo,
        dedicated_allocation: Option<DedicatedAllocation<'_>>,
    ) -> Result<MemoryAlloc, MemoryAllocatorError> {
        let began = Instant::now();
        let made = self.inner.allocate(
            requirements,
            allocation_type,
            create_info,
            dedicated_allocation,
        );
        self.count(began, made)
    }

    fn allocate_dedicated(
        &self,
        memory_type_index: u32,
        allocation_size: DeviceSize,
        dedicated_allocation: Option<DedicatedAllocation<'_>>,
        export_handle_types: ExternalMemoryHandleTypes,
    ) -> Result<MemoryAlloc, MemoryAllocatorError> {
        let began = Instant::now();
        let made = self.inner.allocate_dedicated(
            memory_type_index,
            allocation_size,
            dedicated_allocation,
            export_handle_types,
        );
        self.count(began, made)
    }

    unsafe fn deallocate(&self, allocation: MemoryAlloc) {
        let own = allocation
            .suballocation
            .is_none()
            .then(|| (allocation.device_memory.allocation_size(), Instant::now()));
        // SAFETY: the caller's `allocation` is one of `inner`'s (`count`).
        unsafe { self.inner.deallocate(allocation) };
        if let Some((size, began)) = own {
            Self::add([&self.freed, &self.freed_bytes], size);
            self.add_time(began.elapsed());
        }
    }
}

#[cfg(test)]
mod tests {
    use vulkano::buffer::{BufferUsage, Subbuffer};

    use super::*;
    use crate::device::RenderDevice;

    const MIB: DeviceSize = 1 << 20;

    /// Only memory the host can write is taken in small blocks. Catches the
    /// small size given to what only the card sees, and the large one to a
    /// card's memory the host maps.
    #[test]
    fn only_memory_the_host_writes_is_taken_in_small_blocks() {
        let card = MemoryPropertyFlags::DEVICE_LOCAL;
        let host = MemoryPropertyFlags::HOST_VISIBLE | MemoryPropertyFlags::HOST_COHERENT;
        assert_eq!(block_size(card, 16 << 30), 256 * MIB);
        assert_eq!(block_size(card, 512 * MIB), 64 * MIB);
        for flags in [host, card | host, host | MemoryPropertyFlags::HOST_CACHED] {
            assert_eq!(block_size(flags, 16 << 30), 16 * MIB, "{flags:?}");
            assert_eq!(block_size(flags, 256 * MIB), 16 * MIB, "{flags:?}");
        }
    }

    /// A buffer the host writes and the card reads.
    fn buffer(device: &RenderDevice, bytes: DeviceSize) -> Subbuffer<[u8]> {
        let usage = BufferUsage::STORAGE_BUFFER;
        crate::host_buffer::written_slice(device.memory_allocator(), usage, bytes, "allocate")
            .expect("a buffer")
    }

    /// On a device: a small buffer takes one block and the next none, freeing
    /// both gives nothing back, and a buffer larger than a block is made,
    /// written to its end, and freed, each counted with its size. Catches
    /// vulkano's own sizes, a buffer over a block refused, and a block or a
    /// large buffer uncounted.
    #[test]
    fn a_buffer_larger_than_a_block_has_memory_of_its_own() {
        let Some(device) = crate::gpu_tests::device_or_skip("the memory blocks") else {
            return;
        };
        let start = device.memory_stats();
        let small = buffer(&device, MIB);
        let first = device.memory_stats().since(start);
        assert_eq!((first.taken, first.taken_bytes), (1, HOST_VISIBLE_BLOCK));
        let second = buffer(&device, MIB);
        drop((small, second));
        assert_eq!(device.memory_stats().since(start), first);

        let before = device.memory_stats();
        let bytes = 2 * HOST_VISIBLE_BLOCK + MIB;
        let large = buffer(&device, bytes);
        let made = device.memory_stats().since(before);
        assert_eq!((made.taken, made.freed), (1, 0));
        assert!(made.taken_bytes >= bytes, "{made:?}");
        {
            let mut written = large.write().expect("mapped");
            *written.last_mut().expect("not empty") = 7;
        }
        drop(large);
        let gone = device.memory_stats().since(before);
        assert_eq!((gone.taken, gone.freed), (1, 1));
        assert_eq!(gone.freed_bytes, gone.taken_bytes);
    }
}
