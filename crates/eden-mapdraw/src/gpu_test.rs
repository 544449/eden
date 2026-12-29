//! The GPU gate for this crate's tests: one copy of `eden-render`'s
//! `gpu_tests::device_or_skip` contract.
//!
//! A test that needs a device gets the thing it builds, or a
//! `SKIPPED -- NOT A PASS` line that `EDEN_REQUIRE_VULKAN=1` turns into a
//! failure.
//!
//! Tests creating Vulkan instances in parallel sometimes failed with
//! *"the Vulkan loader is unavailable"* on a machine that has one. Creation is
//! serialised per test process and retried a bounded number of times, so a
//! transient failure is not reported as a missing device; a real absence fails
//! every attempt and is reported as before.

#![allow(clippy::expect_used, reason = "tests only, in this crate and above")]

use std::fmt::Display;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use eden_render::PartAppearance;
use eden_render::offscreen_map::OffscreenMap;

/// White and solid.
pub const WHITE: PartAppearance = PartAppearance {
    base_colour: [1.0; 3],
    atlas: None,
    blend: None,
    alpha_test: None,
};

/// Set to `1` to turn a missing Vulkan device into a test failure.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_VULKAN";
const ATTEMPTS: u32 = 3;
const BACKOFF: Duration = Duration::from_millis(100);

/// `create`'s value, or `None` after announcing a skip.
///
/// `create` runs under a process-wide lock and is retried on any error: every
/// caller builds a device inside it, and an error there is an environment
/// condition, not a defect under test.
///
/// # Panics
///
/// If `EDEN_REQUIRE_VULKAN=1` and every attempt failed.
pub fn or_skip<T, E: Display>(what: &str, mut create: impl FnMut() -> Result<T, E>) -> Option<T> {
    static CREATE: Mutex<()> = Mutex::new(());
    let mut tried = 1_u32;
    let error = loop {
        let result = {
            let _serial = CREATE.lock().unwrap_or_else(PoisonError::into_inner);
            create()
        };
        match result {
            Ok(value) => return Some(value),
            Err(error) if tried >= ATTEMPTS => break error,
            Err(_) => {
                tried = tried.saturating_add(1);
                std::thread::sleep(BACKOFF);
            }
        }
    };
    assert!(
        std::env::var(REQUIRE_ENV).as_deref() != Ok("1"),
        "{REQUIRE_ENV}=1 and no Vulkan device for {what}: {error}"
    );
    println!(
        "SKIPPED -- NOT A PASS: {what} needs a Vulkan device and none is available \
         ({error}). Set {REQUIRE_ENV}=1 to make this a failure."
    );
    None
}

/// An empty map view of 16 x 16 pixels, for a test that needs its scene;
/// `None`: skipped.
pub fn small_map(what: &str) -> Option<OffscreenMap> {
    or_skip(what, || {
        OffscreenMap::headless(
            [16; 2],
            crate::map_controls::map_scene_camera(),
            eden_render::light::rig_uniform(),
        )
    })
}

/// What `load` makes of one triangle, its vertices a place and a transform
/// group.
pub fn triangle<T>(load: impl FnOnce(eden_render::PartGeometry<'_>) -> T) -> T {
    let corners: [[f32; 3]; 3] = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let vertices: Vec<u8> = corners
        .iter()
        .flat_map(|[x, y, z]| [*x, *y, *z, 0.0])
        .flat_map(f32::to_le_bytes)
        .collect();
    load(eden_render::PartGeometry {
        desc: eden_assets::model::MeshDesc {
            group_offset: std::num::NonZeroU16::new(12),
            ..eden_assets::model::MeshDesc::bare(
                3,
                std::num::NonZeroU16::new(16).expect("not zero"),
                3,
            )
        },
        vertices: &vertices,
        indices: &[0, 0, 1, 0, 2, 0],
        min: [0.0; 3],
        max: [1.0, 1.0, 0.0],
    })
}
