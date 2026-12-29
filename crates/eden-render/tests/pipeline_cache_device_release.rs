//! `pipeline_cache`'s device list must not keep a device alive
//! (`pipeline_cache.rs`: "Every live device's cache"; `save` "Writes the
//! first live device's cache"). Its own test process: the list and the file
//! are process-global.

#![allow(clippy::expect_used)]

use std::path::PathBuf;
use std::sync::Arc;

use eden_render::pipeline_cache::{self, Saved};

use crate::common;
use common::device_or_skip;

/// **A dropped device is released, and `save` then writes the device that is
/// live.** A vulkano `PipelineCache` owns an `Arc<Device>`, so the list holds
/// the cache weakly and the `RenderDevice` keeps it. Held strongly, every
/// device would stay alive and `save` would keep writing the FIRST one's cache.
#[test]
fn a_dropped_device_is_released_and_save_writes_the_live_devices_cache() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("pipeline_cache_device_release");
    std::fs::create_dir_all(&dir).expect("the test directory");
    let path = dir.join("pipeline-cache.bin");
    let _gone = std::fs::remove_file(&path);
    pipeline_cache::set_file(Some(path.clone()));

    let Some(first) = device_or_skip("the first device") else {
        return;
    };
    assert!(
        matches!(pipeline_cache::save(), Ok(Saved::Wrote(_))),
        "the first device's empty cache is written"
    );
    let weak = Arc::downgrade(first.device());
    drop(first);
    assert_eq!(
        weak.strong_count(),
        0,
        "the dropped device is released (the cache list holds it)"
    );

    std::fs::write(&path, b"garbage").expect("write garbage");
    let Some(second) = device_or_skip("the second device") else {
        return;
    };
    let saved = pipeline_cache::save();
    assert!(
        matches!(saved, Ok(Saved::Wrote(_))),
        "the live device's started-empty cache replaces the refused file: {saved:?}"
    );
    drop(second);
    pipeline_cache::set_file(None);
    let _gone = std::fs::remove_file(&path);
}
