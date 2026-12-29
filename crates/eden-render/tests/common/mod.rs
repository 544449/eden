//! Shared GPU gate for `eden-render`'s integration tests.
//!
//! The contract is `src/gpu_tests.rs`'s, which a `tests/` file cannot reach
//! (`pub(crate)`): a device, or a `SKIPPED -- NOT A PASS` line that
//! `EDEN_REQUIRE_VULKAN=1` turns into a failure.
//!
//! Tests creating instances in parallel can fail with *"the Vulkan loader is
//! unavailable"* on a machine that has one. Creation is serialised per test
//! process and retried a bounded number of times, so a transient failure is
//! not reported as a missing device; a real absence fails every attempt and
//! is reported as one.
//!
//! At most [`TURNS`] tests of a process hold a device at a time: a map takes
//! about three gigabytes of the card, and a driver may end the process when the
//! card is full instead of returning an error.

use std::fmt::Display;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use eden_render::light::LightRig;
use eden_render::offscreen_map::OffscreenMap;
use eden_render::{RenderDevice, RenderError, SceneCamera, instance};
use vulkano::{Validated, VulkanError};

/// Set to `1` to turn a missing Vulkan device into a test failure.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_VULKAN";
const ATTEMPTS: u32 = 3;
const BACKOFF: Duration = Duration::from_millis(100);

/// How many tests of a process hold a device at the same time.
pub(crate) const TURNS: usize = 3;
/// The tests that hold one now.
static TAKEN: Mutex<usize> = Mutex::new(0);
static FREED: Condvar = Condvar::new();

/// A test's turn on the card, given back as its thread ends: after the last
/// device on its stack is gone, a panic included.
struct Turn;

impl Turn {
    fn wait() -> Self {
        let taken = TAKEN.lock().unwrap_or_else(PoisonError::into_inner);
        let mut taken = FREED
            .wait_while(taken, |taken| *taken >= TURNS)
            .unwrap_or_else(PoisonError::into_inner);
        *taken = taken.saturating_add(1);
        Self
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut taken = TAKEN.lock().unwrap_or_else(PoisonError::into_inner);
        *taken = taken.saturating_sub(1);
        FREED.notify_one();
    }
}

/// Waits for this thread's turn. One turn whatever it makes: a test with two
/// maps cannot wait for itself.
///
/// The thread keeps it to its end. So tests that share a lock of their own call
/// this BEFORE they take the lock: else the turns can all be held by tests that
/// wait for the lock, and its holder waits for a turn.
#[allow(dead_code, reason = "the tests with such a lock call it, not all")]
pub(crate) fn take_turn() {
    thread_local!(static TURN: Turn = Turn::wait());
    TURN.with(|_| ());
}

/// `create` under a process-wide lock, retried while `transient` holds.
fn serialised<T>(
    mut create: impl FnMut() -> Result<T, RenderError>,
    transient: impl Fn(&RenderError) -> bool,
) -> Result<T, RenderError> {
    static CREATE: Mutex<()> = Mutex::new(());
    take_turn();
    let mut tried = 1;
    loop {
        let result = {
            let _serial = CREATE.lock().unwrap_or_else(PoisonError::into_inner);
            create()
        };
        match result {
            Err(error) if tried < ATTEMPTS && transient(&error) => {
                tried = tried.saturating_add(1);
                std::thread::sleep(BACKOFF);
            }
            result => return result,
        }
    }
}

/// Announces a skip, or panics under `EDEN_REQUIRE_VULKAN=1`.
fn announce_skip(what: &str, error: &dyn Display) {
    assert!(
        std::env::var(REQUIRE_ENV).as_deref() != Ok("1"),
        "{REQUIRE_ENV}=1 and no Vulkan device for {what}: {error}"
    );
    println!(
        "SKIPPED -- NOT A PASS: no Vulkan device for {what}: {error}. \
         Set {REQUIRE_ENV}=1 to make this a failure."
    );
}

/// A headless device, or `None` after announcing a skip.
///
/// Every error is a missing device here, as in `gpu_tests::device_or_skip`.
#[allow(dead_code, reason = "used by some integration tests, not all")]
pub(crate) fn device_or_skip(what: &str) -> Option<RenderDevice> {
    let attempt = serialised(
        || {
            let instance = instance::headless_instance()?;
            // Enumerate first, so "loader present, no ICD" is reported as such
            // rather than as a device-creation failure.
            instance::physical_devices(&instance)?;
            RenderDevice::new(&instance, None)
        },
        |_| true,
    );
    match attempt {
        Ok(device) => Some(device),
        Err(error) => {
            announce_skip(what, &error);
            None
        }
    }
}

/// Whether `error` says that there is no loader, no driver or no device. A
/// loader without a driver refuses the instance itself.
fn no_device(error: &RenderError) -> bool {
    match error {
        RenderError::Loader(_) | RenderError::NoPhysicalDevice => true,
        RenderError::Vulkan { source, .. } => matches!(
            source.downcast_ref(),
            Some(Validated::Error(VulkanError::IncompatibleDriver))
        ),
        _ => false,
    }
}

/// A headless map shot, or `None` after announcing a skip.
///
/// Only a missing loader, driver or device is a skip; any other build error
/// fails.
///
/// # Panics
///
/// If the map fails to build for a reason other than a missing device.
// Used by some integration tests in this crate, not all. `panic!` outside a
// `#[test]` body: clippy keys off the enclosing item, and a map that will not
// build on a present device is the failure under test.
#[allow(
    dead_code,
    clippy::panic,
    reason = "used by some integration tests, not all; a map that fails on a device is the failure"
)]
pub(crate) fn map_or_skip(
    what: &str,
    extent: [u32; 2],
    framing: SceneCamera,
    rig: &LightRig,
) -> Option<OffscreenMap> {
    match serialised(|| OffscreenMap::headless(extent, framing, *rig), no_device) {
        Ok(map) => Some(map),
        Err(error) if no_device(&error) => {
            announce_skip(what, &error);
            None
        }
        Err(error) => panic!("the offscreen map would not build for {what}: {error}"),
    }
}
