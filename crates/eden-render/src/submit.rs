//! **A refused submission comes back
//! as a [`RenderError`] at Eden's call site**, and is not tried again.
//!
//! vulkano checks every resource a command buffer uses before it submits
//! (`sync::future::queue_submit`) and locks nothing when one is refused
//! (`AlreadyInUse`: a host write guard held on another thread). The refused
//! future is the trap: `CommandBufferExecFuture`'s and
//! `SemaphoreSignalFuture`'s `Drop` submit again and wait for the whole
//! queue (upstream they also unwrap; `EDEN PATCH 6` in the vendored vulkano),
//! and `then_signal_fence_and_flush` drops it on its error path. These flush
//! the signal themselves and, refused, leak the chain (its command buffer
//! and resources stay allocated; nothing was submitted or locked).
//!
//! An upload that is waited for ([`Submit::finished`]) meets the same trap
//! later, when the wait for its fence fails.
//!
//! On a lost device the chain is dropped instead: it refuses the second
//! submission and every wait at once, and a frame's chain holds the old
//! swapchain, which the window's next one replaces.
//!
//! Eden-original.

use std::sync::Arc;

use vulkano::command_buffer::{
    AutoCommandBufferBuilder, CommandBufferUsage, PrimaryAutoCommandBuffer,
};
use vulkano::sync::GpuFuture;
use vulkano::sync::future::{FenceSignalFuture, SemaphoreSignalFuture};
use vulkano::{Validated, VulkanError};

use crate::device::RenderDevice;
use crate::error::RenderError;

/// Lets go of a chain whose submission or wait failed: dropped if the device
/// is lost, else leaked (module docs).
fn give_up(chain: impl GpuFuture, lost: bool) {
    if lost {
        drop(chain);
    } else {
        std::mem::forget(chain);
    }
}

/// Whether a refused submission says that the device is lost.
const fn is_lost(refusal: &Validated<VulkanError>) -> bool {
    matches!(refusal, Validated::Error(VulkanError::DeviceLost))
}

/// Submission with a refusal as an error (module docs), for any future
/// ending in a command buffer.
pub(crate) trait Submit: GpuFuture + Sized {
    /// Submitted, signalling a fence.
    ///
    /// # Errors
    ///
    /// The submission refused (`what`); the chain is leaked, or dropped on a
    /// lost device.
    fn fenced(self, what: &'static str) -> Result<FenceSignalFuture<Self>, RenderError> {
        let fenced = self.then_signal_fence();
        if let Err(error) = fenced.flush() {
            give_up(fenced, is_lost(&error));
            return Err(RenderError::vulkan(what)(error));
        }
        Ok(fenced)
    }

    /// Submitted and waited for, as long as it takes: an upload its caller
    /// needs at once.
    ///
    /// # Errors
    ///
    /// The submission refused, or its wait failed, as on a device lost before
    /// it finished (`what`); the chain as in [`Submit::fenced`].
    fn finished(self, what: &'static str) -> Result<(), RenderError> {
        let fenced = self.fenced(what)?;
        if let Err(error) = fenced.wait(None) {
            give_up(fenced, is_lost(&error));
            return Err(RenderError::vulkan(what)(error));
        }
        Ok(())
    }

    /// Submitted, signalling a semaphore the next submission (the present)
    /// waits.
    ///
    /// # Errors
    ///
    /// As [`Submit::fenced`].
    fn signalled(self, what: &'static str) -> Result<SemaphoreSignalFuture<Self>, RenderError> {
        let signalled = self.then_signal_semaphore();
        if let Err(error) = signalled.flush() {
            give_up(signalled, is_lost(&error));
            return Err(RenderError::vulkan(what)(error));
        }
        Ok(signalled)
    }
}

impl<F: GpuFuture> Submit for F {}

/// The four failure contexts of [`run_now`] for `what`.
macro_rules! contexts {
    ($what:literal) => {
        [
            concat!("begin ", $what),
            concat!("build ", $what),
            concat!("submit ", $what),
            concat!("finish ", $what),
        ]
    };
}
pub(crate) use contexts;

/// What `record` puts into a one-time command buffer, submitted on the
/// device's queue after the frame gate's queued host writes, and waited for.
///
/// # Errors
///
/// `record`'s own, and each step's under its context ([`contexts`]).
pub(crate) fn run_now<T>(
    device: &RenderDevice,
    [begin, build, submit, finish]: [&'static str; 4],
    record: impl FnOnce(
        &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    ) -> Result<T, RenderError>,
) -> Result<T, RenderError> {
    let mut builder = AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )
    .map_err(RenderError::vulkan(begin))?;
    let recorded = record(&mut builder)?;
    let command_buffer = builder.build().map_err(RenderError::vulkan(build))?;
    // The frame gate's queued host writes first.
    device.frame_gate().apply()?;
    vulkano::sync::now(Arc::clone(device.device()))
        .then_execute(Arc::clone(device.queue()), command_buffer)
        .map_err(RenderError::vulkan(submit))?
        .finished(finish)?;
    Ok(recorded)
}

#[cfg(test)]
mod failing_driver;

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vulkano::command_buffer::{
        AutoCommandBufferBuilder, CommandBufferExecFuture, CommandBufferUsage,
        PrimaryAutoCommandBuffer,
    };
    use vulkano::sync::future::NowFuture;

    use super::*;

    /// An empty one-time command buffer.
    pub(super) fn commands(device: &crate::RenderDevice) -> Arc<PrimaryAutoCommandBuffer> {
        AutoCommandBufferBuilder::primary(
            device.command_buffer_allocator(),
            device.queue().queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )
        .expect("a command buffer")
        .build()
        .expect("the commands")
    }

    /// A chain vulkano refuses to submit (its one-time commands have run
    /// already) is flushed, dropped, and given a semaphore: each time nothing
    /// still holds the commands and the device takes other work.
    ///
    /// **Fails if** vulkano unwraps the refusal (its `EDEN PATCH 6` gone), in
    /// the flush or in the commands' or the semaphore's `Drop`, as on a lost
    /// device, or signals a submission finished that was never made.
    #[test]
    fn a_refused_chain_is_an_error_and_is_dropped_without_a_panic() {
        type Chain = CommandBufferExecFuture<NowFuture>;
        type Refusal = (&'static str, fn(Chain));
        let Some(device) = crate::gpu_tests::device_or_skip("a refused chain") else {
            return;
        };
        let chain = |commands: &Arc<PrimaryAutoCommandBuffer>| {
            vulkano::sync::now(Arc::clone(device.device()))
                .then_execute(Arc::clone(device.queue()), Arc::clone(commands))
                .expect("the submission")
        };
        let refused: [Refusal; 3] = [
            ("flush", |chain| assert!(chain.flush().is_err())),
            ("submission dropped", drop),
            ("semaphore dropped", |chain| {
                drop(chain.then_signal_semaphore());
            }),
        ];
        for (what, refuse) in refused {
            let spent = commands(&device);
            chain(&spent).finished("run once").expect("the first run");
            refuse(chain(&spent));
            assert_eq!(Arc::strong_count(&spent), 1, "{what}: let go");
            chain(&commands(&device)).finished("run after").expect(what);
        }
    }
}
