//! GWToolbox's Performance window reads Eden's own frame
//! phases, the numbers the map view already takes for `frame_stats` and
//! `EDEN_FRAME_TIMING` (`crate::frame_timing::FrameSplit`'s host stages,
//! the renderer's record passes and `FramePhases::submit_and_wait`): no
//! second timer. While the window is open ([`arm`], GWToolbox's
//! `SetProfilingEnabled(visible)`) each presented frame is queued; the
//! world UI takes the queue ([`drain`]). The one
//! reader is the Performance window, its Profiler tab included (the GPU
//! passes only while that tab shows, [`show_tab`]).
//!
//! Eden-original; no reference-project provenance.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use eden_render::CpuPhase;
use eden_ui::game::performance_window::PROFILER_TAB;

/// The most frames kept between two drains (**OURS**).
const QUEUE_MAX: usize = 1024;

/// The window's tabs (GWToolbox's names after the first).
pub const TABS: [&str; eden_ui::game::performance_window::TABS] =
    ["Profiler", "Modules", "UI Messages", "Compare"];

/// One presented frame, microseconds.
#[derive(Clone, Debug)]
pub struct Sample {
    /// Since the previous presented frame began.
    pub period_us: Option<u64>,
    /// The host's stages.
    pub host: Vec<(&'static str, u64)>,
    /// The record's passes.
    pub record: Vec<(&'static str, u64)>,
    /// The submit, present and fence wait.
    pub present_us: u64,
    /// The GPU passes of the last frame whose stamps were read
    /// (empty while no timer runs).
    pub gpu: Vec<(&'static str, u64)>,
}

/// The reader's switch.
static ARMED: AtomicBool = AtomicBool::new(false);
/// The tab shown while [`ARMED`].
static TAB: AtomicUsize = AtomicUsize::new(PROFILER_TAB);
/// The queue: the last frame's start and the frames since the last drain.
static QUEUE: Mutex<(Option<Instant>, Vec<Sample>)> = Mutex::new((None, Vec::new()));

fn us(d: Duration) -> u64 {
    u64::try_from(d.as_micros()).unwrap_or(u64::MAX)
}

/// Whether the renderer should time its passes on the GPU.
pub fn gpu_wanted() -> bool {
    ARMED.load(Ordering::Relaxed) && TAB.load(Ordering::Relaxed) == PROFILER_TAB
}

/// The report's line: whether the Performance window is open, whose own work
/// is in the frame it measures.
pub fn report_line() -> String {
    let state = match TAB.load(Ordering::Relaxed) {
        _ if !ARMED.load(Ordering::Relaxed) => "closed".to_owned(),
        tab => format!(
            "open on its {} tab: the frame above holds the window's own work",
            TABS.get(tab).unwrap_or(&"unknown")
        ),
    };
    format!("meter    the Performance window is {state}")
}

/// The frames are queued from now on, or stop and the queue is dropped.
pub fn arm(on: bool) {
    if ARMED.swap(on, Ordering::Relaxed) != on && !on {
        *QUEUE.lock().unwrap_or_else(PoisonError::into_inner) = (None, Vec::new());
    }
}

/// The window shows `tab`: the GPU passes are timed while it is the
/// Profiler's.
pub fn show_tab(tab: usize) {
    TAB.store(tab, Ordering::Relaxed);
}

/// One presented frame that began at `began`.
pub fn frame(
    began: Instant,
    (host, record): (&[CpuPhase], &[CpuPhase]),
    present: Duration,
    gpu: &[eden_render::gpu_timing::GpuPhase],
) {
    if !ARMED.load(Ordering::Relaxed) {
        return;
    }
    let mut q = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
    let period_us = q.0.map(|prev| us(began.saturating_duration_since(prev)));
    q.0 = Some(began);
    if q.1.len() >= QUEUE_MAX {
        q.1.remove(0);
    }
    q.1.push(Sample {
        period_us,
        host: host.iter().map(|&(n, d)| (n, us(d))).collect(),
        record: record.iter().map(|&(n, d)| (n, us(d))).collect(),
        present_us: us(present),
        gpu: gpu.iter().map(|&(n, d)| (n, us(d))).collect(),
    });
}

/// The frames since the last call, oldest first.
pub fn drain() -> Vec<Sample> {
    std::mem::take(&mut QUEUE.lock().unwrap_or_else(PoisonError::into_inner).1)
}
