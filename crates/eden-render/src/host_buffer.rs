//! The buffers the passes allocate, by how the host and the card reach them:
//! written by the host in device memory, staged for a copy, or read back.
//!
//! `context` names the allocation in the error.
//!
//! Eden-original.

use std::sync::Arc;

use vulkano::{
    buffer::{Buffer, BufferContents, BufferCreateInfo, BufferUsage, Subbuffer},
    memory::allocator::{AllocationCreateInfo, MemoryAllocator, MemoryTypeFilter},
};

use crate::error::RenderError;

const WRITTEN: MemoryTypeFilter =
    MemoryTypeFilter::PREFER_DEVICE.union(MemoryTypeFilter::HOST_SEQUENTIAL_WRITE);
const STAGED: MemoryTypeFilter =
    MemoryTypeFilter::PREFER_HOST.union(MemoryTypeFilter::HOST_SEQUENTIAL_WRITE);
const READ_BACK: MemoryTypeFilter =
    MemoryTypeFilter::PREFER_HOST.union(MemoryTypeFilter::HOST_RANDOM_ACCESS);

fn infos(usage: BufferUsage, memory: MemoryTypeFilter) -> (BufferCreateInfo, AllocationCreateInfo) {
    (
        BufferCreateInfo {
            usage,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: memory,
            ..Default::default()
        },
    )
}

/// `data` as a `usage` buffer the host writes, in device memory.
pub(crate) fn written<I>(
    allocator: Arc<dyn MemoryAllocator>,
    usage: BufferUsage,
    data: I,
    context: &'static str,
) -> Result<Subbuffer<[I::Item]>, RenderError>
where
    I: IntoIterator,
    I::IntoIter: ExactSizeIterator,
    I::Item: BufferContents,
{
    let (buffer, memory) = infos(usage, WRITTEN);
    Buffer::from_iter(allocator, buffer, memory, data).map_err(RenderError::vulkan(context))
}

/// [`written`] for one value.
pub(crate) fn written_one<T: BufferContents>(
    allocator: Arc<dyn MemoryAllocator>,
    usage: BufferUsage,
    data: T,
    context: &'static str,
) -> Result<Subbuffer<T>, RenderError> {
    let (buffer, memory) = infos(usage, WRITTEN);
    Buffer::from_data(allocator, buffer, memory, data).map_err(RenderError::vulkan(context))
}

/// [`written_one`] left unwritten.
pub(crate) fn written_sized<T: BufferContents>(
    allocator: Arc<dyn MemoryAllocator>,
    usage: BufferUsage,
    context: &'static str,
) -> Result<Subbuffer<T>, RenderError> {
    let (buffer, memory) = infos(usage, WRITTEN);
    Buffer::new_sized(allocator, buffer, memory).map_err(RenderError::vulkan(context))
}

/// [`written`] left unwritten, `len` elements (at least one).
pub(crate) fn written_slice<T: BufferContents>(
    allocator: Arc<dyn MemoryAllocator>,
    usage: BufferUsage,
    len: u64,
    context: &'static str,
) -> Result<Subbuffer<[T]>, RenderError> {
    let (buffer, memory) = infos(usage, WRITTEN);
    Buffer::new_slice(allocator, buffer, memory, len.max(1)).map_err(RenderError::vulkan(context))
}

/// [`written`] as `len` (at least one) defaults.
pub(crate) fn written_defaults<T: BufferContents + Copy + Default>(
    allocator: Arc<dyn MemoryAllocator>,
    usage: BufferUsage,
    len: usize,
    context: &'static str,
) -> Result<Subbuffer<[T]>, RenderError> {
    let defaults = std::iter::repeat_n(T::default(), len.max(1));
    written(allocator, usage, defaults, context)
}

/// `data` in host memory, the source of a copy.
pub(crate) fn staged<I>(
    allocator: Arc<dyn MemoryAllocator>,
    data: I,
    context: &'static str,
) -> Result<Subbuffer<[I::Item]>, RenderError>
where
    I: IntoIterator,
    I::IntoIter: ExactSizeIterator,
    I::Item: BufferContents,
{
    let (buffer, memory) = infos(BufferUsage::TRANSFER_SRC, STAGED);
    Buffer::from_iter(allocator, buffer, memory, data).map_err(RenderError::vulkan(context))
}

/// `len` elements in host memory for the card to copy into and the host to
/// read.
pub(crate) fn read_back<T: BufferContents>(
    allocator: Arc<dyn MemoryAllocator>,
    len: u64,
    context: &'static str,
) -> Result<Subbuffer<[T]>, RenderError> {
    let (buffer, memory) = infos(BufferUsage::TRANSFER_DST, READ_BACK);
    Buffer::new_slice(allocator, buffer, memory, len).map_err(RenderError::vulkan(context))
}

/// [`read_back`] starting as `data`.
pub(crate) fn read_back_of<I>(
    allocator: Arc<dyn MemoryAllocator>,
    data: I,
    context: &'static str,
) -> Result<Subbuffer<[I::Item]>, RenderError>
where
    I: IntoIterator,
    I::IntoIter: ExactSizeIterator,
    I::Item: BufferContents,
{
    let (buffer, memory) = infos(BufferUsage::TRANSFER_DST, READ_BACK);
    Buffer::from_iter(allocator, buffer, memory, data).map_err(RenderError::vulkan(context))
}
