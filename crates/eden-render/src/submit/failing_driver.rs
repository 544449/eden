//! What a chain keeps when the driver refuses a submission or a wait: a real
//! device whose submit and wait answers a test replaces.
//!
//! The vendored vulkano's `EDEN PATCH 6` and
//! [`super::give_up`] are what is tested. The two futures of a swapchain
//! follow the same rule and need a window, so they are not tested here.
//!
//! Eden-original.

use std::cell::Cell;
use std::ffi::{CStr, c_char};
use std::sync::{Arc, OnceLock};

use ash::vk;
use vulkano::VulkanLibrary;
use vulkano::command_buffer::{CommandBufferExecFuture, PrimaryAutoCommandBuffer};
use vulkano::instance::{Instance, InstanceCreateFlags, InstanceCreateInfo};
use vulkano::library::Loader;
use vulkano::sync::GpuFuture;
use vulkano::sync::future::NowFuture;

use super::tests::commands;
use super::{RenderError, Submit};
use crate::RenderDevice;

thread_local! {
    /// The answer to this thread's submissions, in place of making them.
    static SUBMIT: Cell<Option<vk::Result>> = const { Cell::new(None) };
    /// The answer to this many of this thread's next waits, once waited.
    static WAIT: Cell<(u32, vk::Result)> = const { Cell::new((0, vk::Result::SUCCESS)) };
}

static DEVICE_PROC: OnceLock<vk::PFN_vkGetDeviceProcAddr> = OnceLock::new();
static QUEUE_SUBMIT: OnceLock<vk::PFN_vkQueueSubmit> = OnceLock::new();
static QUEUE_WAIT: OnceLock<vk::PFN_vkQueueWaitIdle> = OnceLock::new();
static FENCE_WAIT: OnceLock<vk::PFN_vkWaitForFences> = OnceLock::new();

/// The real answer to a wait, or the test's.
fn waited(real: vk::Result) -> vk::Result {
    let (left, answer) = WAIT.get();
    let Some(less) = left.checked_sub(1) else {
        return real;
    };
    WAIT.set((less, answer));
    answer
}

unsafe extern "system" fn queue_submit(
    queue: vk::Queue,
    count: u32,
    infos: *const vk::SubmitInfo<'_>,
    fence: vk::Fence,
) -> vk::Result {
    if let Some(answer) = SUBMIT.get() {
        return answer;
    }
    let real = QUEUE_SUBMIT.get().expect("the real vkQueueSubmit");
    // SAFETY: the driver's own function, with its caller's arguments.
    unsafe { real(queue, count, infos, fence) }
}

unsafe extern "system" fn queue_wait_idle(queue: vk::Queue) -> vk::Result {
    let real = QUEUE_WAIT.get().expect("the real vkQueueWaitIdle");
    // SAFETY: the driver's own function, with its caller's arguments.
    waited(unsafe { real(queue) })
}

unsafe extern "system" fn wait_for_fences(
    device: vk::Device,
    count: u32,
    fences: *const vk::Fence,
    all: vk::Bool32,
    timeout: u64,
) -> vk::Result {
    let real = FENCE_WAIT.get().expect("the real vkWaitForFences");
    // SAFETY: the driver's own function, with its caller's arguments.
    waited(unsafe { real(device, count, fences, all, timeout) })
}

unsafe extern "system" fn device_proc(
    device: vk::Device,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    let real = DEVICE_PROC.get().expect("the real vkGetDeviceProcAddr");
    // SAFETY: the loader's own function, with its caller's arguments.
    let found = unsafe { real(device, name) }?;
    // SAFETY: a function's name, NUL-terminated by its caller.
    let name = unsafe { CStr::from_ptr(name) };
    // SAFETY: each name's pointer is taken as, and replaced by, a function of
    // the type the Vulkan specification gives that name.
    Some(unsafe {
        match name.to_bytes() {
            b"vkQueueSubmit" => {
                QUEUE_SUBMIT
                    .get_or_init(|| std::mem::transmute::<Raw, vk::PFN_vkQueueSubmit>(found));
                std::mem::transmute::<vk::PFN_vkQueueSubmit, Raw>(queue_submit)
            }
            b"vkQueueWaitIdle" => {
                QUEUE_WAIT
                    .get_or_init(|| std::mem::transmute::<Raw, vk::PFN_vkQueueWaitIdle>(found));
                std::mem::transmute::<vk::PFN_vkQueueWaitIdle, Raw>(queue_wait_idle)
            }
            b"vkWaitForFences" => {
                FENCE_WAIT
                    .get_or_init(|| std::mem::transmute::<Raw, vk::PFN_vkWaitForFences>(found));
                std::mem::transmute::<vk::PFN_vkWaitForFences, Raw>(wait_for_fences)
            }
            _ => found,
        }
    })
}

/// A Vulkan function of any type.
type Raw = unsafe extern "system" fn();

/// The machine's Vulkan, its devices' submit and waits replaced by the above.
struct Failing(Arc<VulkanLibrary>);

// SAFETY: answers as the machine's loader does, with functions of the same
// types that live as long as the program.
unsafe impl Loader for Failing {
    unsafe fn get_instance_proc_addr(
        &self,
        instance: vk::Instance,
        name: *const c_char,
    ) -> vk::PFN_vkVoidFunction {
        // SAFETY: the loader's own function, with its caller's arguments.
        let found = unsafe { self.0.get_instance_proc_addr(instance, name) }?;
        // SAFETY: a function's name, NUL-terminated by its caller.
        if unsafe { CStr::from_ptr(name) } != c"vkGetDeviceProcAddr" {
            return Some(found);
        }
        // SAFETY: the type the Vulkan specification gives that name.
        Some(unsafe {
            DEVICE_PROC
                .get_or_init(|| std::mem::transmute::<Raw, vk::PFN_vkGetDeviceProcAddr>(found));
            std::mem::transmute::<vk::PFN_vkGetDeviceProcAddr, Raw>(device_proc)
        })
    }
}

fn failing_instance() -> Result<Arc<Instance>, RenderError> {
    let real = VulkanLibrary::new().map_err(RenderError::Loader)?;
    let library = VulkanLibrary::with_loader(Failing(real)).map_err(RenderError::Loader)?;
    Instance::new(
        library,
        InstanceCreateInfo {
            flags: InstanceCreateFlags::ENUMERATE_PORTABILITY,
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the Vulkan instance"))
}

/// Runs `test` with submissions answered by `submit` and the next `waits`
/// waits by `answer`; the driver answers again after it.
fn failing<T>(
    submit: Option<vk::Result>,
    (waits, answer): (u32, vk::Result),
    test: impl FnOnce() -> T,
) -> T {
    SUBMIT.set(submit);
    WAIT.set((waits, answer));
    let result = test();
    SUBMIT.set(None);
    WAIT.set((0, vk::Result::SUCCESS));
    result
}

const LOST: vk::Result = vk::Result::ERROR_DEVICE_LOST;
const NO_MEMORY: vk::Result = vk::Result::ERROR_OUT_OF_DEVICE_MEMORY;

fn chain(
    device: &RenderDevice,
    commands: &Arc<PrimaryAutoCommandBuffer>,
) -> CommandBufferExecFuture<NowFuture> {
    vulkano::sync::now(Arc::clone(device.device()))
        .then_execute(Arc::clone(device.queue()), Arc::clone(commands))
        .expect("the submission")
}

/// Whether `chain`'s commands are still held after `let_go` had it.
fn held<F>(device: &RenderDevice, let_go: F) -> bool
where
    F: FnOnce(&Arc<PrimaryAutoCommandBuffer>),
{
    let commands = commands(device);
    let_go(&commands);
    Arc::strong_count(&commands) > 1
}

/// A chain dropped when its wait fails is let go on a lost device and kept
/// after any other error: the card may still run its commands. **Fails if**
/// a clean-up of vulkano's takes every failed wait for a finished one, or
/// panics on one.
#[test]
fn a_failed_wait_keeps_what_the_card_may_still_use() {
    let what = "a wait the driver fails";
    let Some(device) = crate::gpu_tests::device_on_or_skip(what, failing_instance) else {
        return;
    };
    for (waits, answer, kept) in [
        (0, vk::Result::SUCCESS, false),
        (u32::MAX, LOST, false),
        (u32::MAX, NO_MEMORY, true),
    ] {
        let dropped = |chain: &dyn Fn(&Arc<PrimaryAutoCommandBuffer>)| {
            held(&device, |commands| {
                failing(None, (waits, answer), || chain(commands));
            })
        };
        assert_eq!(
            dropped(&|c| drop(chain(&device, c))),
            kept,
            "commands, {answer:?}"
        );
        assert_eq!(
            dropped(&|c| drop(chain(&device, c).then_signal_semaphore())),
            kept,
            "a semaphore, {answer:?}"
        );
        assert_eq!(
            dropped(&|c| drop(chain(&device, c).then_signal_fence())),
            kept,
            "a fence, {answer:?}"
        );
    }
}

/// The chain before is kept with the one whose wait failed, although its own
/// wait would succeed: the later commands may still wait for its semaphore.
/// **Fails if** the future before is dropped on its own.
#[test]
fn a_failed_wait_keeps_the_chain_before() {
    let what = "a chain whose last wait fails";
    let Some(device) = crate::gpu_tests::device_on_or_skip(what, failing_instance) else {
        return;
    };
    let last = commands(&device);
    let before = held(&device, |before| {
        let chain = chain(&device, before)
            .then_signal_semaphore()
            .then_execute(Arc::clone(device.queue()), Arc::clone(&last))
            .expect("the submission");
        failing(None, (1, NO_MEMORY), || drop(chain));
    });
    assert!(Arc::strong_count(&last) > 1 && before);
}

/// A fence wait asked for (every presented frame's) that fails keeps its
/// chain and its fence for the next wait; a lost device lets them go.
/// **Fails if** the first failed wait drops them, or a chain no wait finished
/// is let go.
#[test]
fn a_failed_fence_wait_can_be_waited_again() {
    let what = "a fence wait the driver fails";
    let Some(device) = crate::gpu_tests::device_on_or_skip(what, failing_instance) else {
        return;
    };
    let submitted = |commands: &Arc<PrimaryAutoCommandBuffer>| {
        chain(&device, commands).fenced("fence").expect("the fence")
    };

    let twice = commands(&device);
    let fenced = submitted(&twice);
    let failed = failing(None, (1, NO_MEMORY), || fenced.wait(None));
    assert!(failed.is_err() && Arc::strong_count(&twice) > 1, "kept");
    fenced.wait(None).expect("the second wait");
    assert_eq!(Arc::strong_count(&twice), 1, "let go");

    for (answer, kept) in [(LOST, false), (NO_MEMORY, true)] {
        let held = held(&device, |commands| {
            let fenced = submitted(commands);
            failing(None, (u32::MAX, answer), || {
                assert!(fenced.wait(None).is_err());
                drop(fenced);
            });
        });
        assert_eq!(held, kept, "{answer:?}");
    }
}

/// An upload waits once for its fence, however long that takes, and is let
/// go; a device lost meanwhile is an error the host rebuilds on, its chain
/// dropped; after any other failed wait the chain is kept, although a later
/// wait would succeed. **Fails if** it asks more than once, either is treated
/// as the other, or the loss goes unsaid.
#[test]
fn an_upload_waits_once_and_says_when_the_device_is_lost() {
    let what = "an upload the driver fails";
    let Some(device) = crate::gpu_tests::device_on_or_skip(what, failing_instance) else {
        return;
    };
    let done = held(&device, |commands| {
        failing(None, (9, vk::Result::SUCCESS), || {
            chain(&device, commands).finished("upload").expect("done");
            assert_eq!(WAIT.get().0, 8, "one wait");
        });
    });
    assert!(!done, "let go");
    for (waits, answer, lost) in [
        (1, LOST, true),
        (u32::MAX, LOST, true),
        (1, NO_MEMORY, false),
        (u32::MAX, NO_MEMORY, false),
    ] {
        let kept = held(&device, |commands| {
            failing(None, (waits, answer), || {
                let error = chain(&device, commands).finished("upload");
                assert_eq!(error.expect_err("failed").is_device_lost(), lost);
            });
        });
        assert_eq!(kept, !lost, "{answer:?}, {waits} waits");
    }
}

/// A submission refused by a lost device lets its chain go, and with it a
/// frame's old swapchain; any other refusal leaks it, as vulkano would
/// submit it again. **Fails if** either is treated as the other.
#[test]
fn a_refused_chain_is_dropped_only_on_a_lost_device() {
    let what = "a submission the driver refuses";
    let Some(device) = crate::gpu_tests::device_on_or_skip(what, failing_instance) else {
        return;
    };
    // After a plain refusal the waits succeed: vulkano alone would let go.
    for (answer, waits, lost) in [(LOST, u32::MAX, true), (NO_MEMORY, 0, false)] {
        let refused = |submit: &dyn Fn(&Arc<PrimaryAutoCommandBuffer>) -> Option<RenderError>| {
            held(&device, |commands| {
                let error = failing(Some(answer), (waits, answer), || submit(commands));
                assert_eq!(error.expect("refused").is_device_lost(), lost);
            })
        };
        assert_eq!(
            refused(&|c| chain(&device, c).fenced("fence").err()),
            !lost,
            "a fence, {answer:?}"
        );
        assert_eq!(
            refused(&|c| chain(&device, c).signalled("semaphore").err()),
            !lost,
            "a semaphore, {answer:?}"
        );
        assert_eq!(
            refused(&|c| chain(&device, c).finished("upload").err()),
            !lost,
            "an upload, {answer:?}"
        );
    }
    // The device still takes other work.
    let after = commands(&device);
    chain(&device, &after)
        .finished("run after")
        .expect("other work");
    assert_eq!(Arc::strong_count(&after), 1);
}
