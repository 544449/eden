//! The Tracy profiler's frame marks,
//! zones and thread names, behind the OFF-by-default `tracy` feature
//! (`cargo build --release -p eden-cli --features tracy`). Without the
//! feature every item here is an empty inline twin, so a default build runs
//! the same code path with nothing to check at run time.
//!
//! - [`start`]: the client, once at process start (it then listens for the
//!   Tracy profiler, Tracy 0.14.x).
//! - [`frame`]: one frame mark per presented (or headless shot) frame.
//! - [`zone`]: a named zone until the guard drops.
//! - [`Stages`]: the stage marks Eden already takes (`FrameSplit`,
//!   `CpuSplit`): each mark ends a zone "stage" whose text names the stage
//!   that ended (a Tracy zone's name is fixed when it begins; a mark names
//!   its stage when it ends).
//! - [`thread_name`]: a thread's name in the profiler (the render workers,
//!   the loader, tile and sweep threads).
//! - [`GpuZones`]: the GPU timestamps `EDEN_FRAME_TIMING` already writes
//!   (`crate::gpu_timing`), sent as one Tracy GPU zone per stamped pass once
//!   the frame's stamps are read. Tracy's GPU clock is anchored at the first
//!   read frame's start stamp, so the GPU track sits about one frame's
//!   latency late against the CPU zones; the passes' lengths are exact.

#[cfg(feature = "tracy")]
mod imp {
    /// Starts the client (once; later calls are no-ops).
    pub fn start() {
        let _ = tracy_client::Client::start();
    }

    /// One frame mark.
    pub fn frame() {
        if let Some(client) = tracy_client::Client::running() {
            client.frame_mark();
        }
    }

    /// The calling thread's name.
    pub fn thread_name(name: &str) {
        if let Some(client) = tracy_client::Client::running() {
            client.set_thread_name(name);
        }
    }

    /// A zone named `name` until it drops.
    #[must_use]
    pub struct Zone(#[expect(dead_code, reason = "held for its drop")] Option<tracy_client::Span>);

    impl std::fmt::Debug for Zone {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Zone")
        }
    }

    /// A zone named `name`, ended when the guard drops.
    pub fn zone(name: &str) -> Zone {
        Zone(
            tracy_client::Client::running()
                .map(|client| client.span_alloc(Some(name), name, "eden", 0, 0)),
        )
    }

    /// A run of stage marks (see the module docs).
    #[derive(Default)]
    pub struct Stages(Option<tracy_client::Span>);

    impl std::fmt::Debug for Stages {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Stages")
        }
    }

    impl Stages {
        /// The first stage begins now.
        pub fn start() -> Self {
            let mut stages = Self::default();
            stages.begin();
            stages
        }

        fn begin(&mut self) {
            self.0 = tracy_client::Client::running()
                .map(|client| client.span_alloc(Some("stage"), "stage", "eden", 0, 0));
        }

        /// The stage `name` ended now; the next begins.
        pub fn mark(&mut self, name: &str) {
            if let Some(span) = self.0.take() {
                span.emit_text(name);
            }
            self.begin();
        }
    }

    /// Tracy's GPU context for one timestamp pool (see the module docs).
    #[derive(Default)]
    pub struct GpuZones(Option<tracy_client::GpuContext>);

    impl std::fmt::Debug for GpuZones {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("GpuZones")
        }
    }

    impl GpuZones {
        /// One read frame: `ticks[0]` its start, `ticks[n + 1]` the end of
        /// `labels[n]`, on a clock of `period_ns` nanoseconds a tick.
        pub fn frame(&mut self, period_ns: f64, ticks: &[i64], labels: &[&str]) {
            let Some(client) = tracy_client::Client::running() else {
                return;
            };
            let (Some(&start), true) = (ticks.first(), tracy_client::Client::is_connected()) else {
                return;
            };
            if self.0.is_none() {
                #[expect(clippy::cast_possible_truncation, reason = "a tick period in ns")]
                let period = period_ns as f32;
                self.0 = client
                    .new_gpu_context(
                        Some("eden"),
                        tracy_client::GpuContextType::Vulkan,
                        start,
                        period,
                    )
                    .ok();
            }
            let Some(context) = self.0.as_ref() else {
                return;
            };
            for (label, pair) in labels.iter().zip(ticks.windows(2)) {
                let [from, to] = [pair.first(), pair.get(1)];
                let (Some(&from), Some(&to)) = (from, to) else {
                    continue;
                };
                if let Ok(mut span) = context.span_alloc(label, label, "eden", 0) {
                    span.end_zone();
                    span.upload_timestamp_start(from);
                    span.upload_timestamp_end(to);
                }
            }
        }
    }
}

#[cfg(not(feature = "tracy"))]
mod imp {
    /// Without the `tracy` feature: nothing.
    #[inline]
    pub const fn start() {}

    /// Without the `tracy` feature: nothing.
    #[inline]
    pub const fn frame() {}

    /// Without the `tracy` feature: nothing.
    #[inline]
    pub const fn thread_name(_: &str) {}

    /// Without the `tracy` feature: an empty guard.
    #[must_use]
    #[derive(Debug)]
    pub struct Zone;

    /// Without the `tracy` feature: an empty guard.
    #[inline]
    pub const fn zone(_: &str) -> Zone {
        Zone
    }

    /// Without the `tracy` feature: nothing.
    #[derive(Debug, Default)]
    pub struct Stages;

    impl Stages {
        /// Without the `tracy` feature: nothing.
        #[inline]
        pub const fn start() -> Self {
            Self
        }

        /// Without the `tracy` feature: nothing.
        #[inline]
        pub const fn mark(&mut self, _: &str) {}
    }

    /// Without the `tracy` feature: nothing.
    #[derive(Debug, Default)]
    pub struct GpuZones;

    impl GpuZones {
        /// Without the `tracy` feature: nothing.
        #[inline]
        pub const fn frame(&mut self, _: f64, _: &[i64], _: &[&str]) {}
    }
}

pub use imp::{GpuZones, Stages, Zone, frame, start, thread_name, zone};
