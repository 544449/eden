//! The in-game frame profiler's graphs,
//! `eden_ui::game::profiler_window`, the Performance window's first tab,
//! fed by the Performance window's `eden_base::perf_tap`
//! frames (the frame marks the map view already takes for
//! `EDEN_FRAME_TIMING`, and the renderer's GPU passes, timed only while the
//! tab shows).
//!
//! Eden-original.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use eden_render::gpu_timing::IDLE_LABEL;
use eden_ui::game::profiler_window::{FRAMES, Graph, ProfilerView, Row};

use eden_base::perf_tap::Sample;

/// The shot page's name.
pub const SHOT_PAGE: &str = "dev_profiler";

/// How often the header and the legend's numbers change.
const TEXT_EVERY: Duration = Duration::from_millis(250);
/// The frames the fps is averaged over.
const FPS_FRAMES: usize = 30;

/// Whether a scope of `ms` costs clearly more than one of `than`.
fn is_dearer(ms: f32, than: f32) -> bool {
    ms > than * 1.1 + 0.05
}

/// One graph's scopes (first-seen order) and frames.
#[derive(Debug, Default)]
struct Series {
    names: Vec<&'static str>,
    frames: VecDeque<Vec<f32>>,
    /// The legend: each scope and its average milliseconds a frame, the
    /// dearest first.
    legend: Vec<(usize, f32)>,
}

impl Series {
    /// Adds a frame of `(scope, microseconds)`.
    fn push(&mut self, scopes: impl Iterator<Item = (&'static str, u64)>) {
        let mut row = vec![0.0; self.names.len()];
        for (name, us) in scopes {
            let i = if let Some(i) = self.names.iter().position(|&n| n == name) {
                i
            } else {
                let i = self.names.len();
                self.names.push(name);
                row.push(0.0);
                i
            };
            #[allow(clippy::cast_precision_loss, reason = "a frame's microseconds")]
            let ms = us as f32 / 1000.0;
            if let Some(slot) = row.get_mut(i) {
                *slot += ms;
            }
        }
        if self.frames.len() >= FRAMES {
            self.frames.pop_front();
        }
        self.frames.push_back(row);
    }

    /// The newest frame's total.
    fn last_total(&self) -> f32 {
        self.frames.back().map_or(0.0, |f| f.iter().sum())
    }

    /// Brings the legend's numbers up to date. Its lines keep their places
    /// until one costs clearly more than one above it.
    fn settle(&mut self) {
        self.legend
            .extend((self.legend.len()..self.names.len()).map(|scope| (scope, 0.0)));
        #[allow(clippy::cast_precision_loss, reason = "300 frames")]
        let frames = self.frames.len().max(1) as f32;
        for (scope, ms) in &mut self.legend {
            let all = self.frames.iter().filter_map(|f| f.get(*scope));
            *ms = all.sum::<f32>() / frames;
        }
        let mut least = f32::INFINITY;
        let jumbled = self.legend.iter().any(|&(_, ms)| {
            let above = least;
            least = least.min(ms);
            is_dearer(ms, above)
        });
        if jumbled {
            self.legend.sort_by(|a, b| b.1.total_cmp(&a.1));
        }
    }

    fn graph(&self) -> Graph {
        let row = |&(scope, ms): &(usize, f32)| {
            let name = (*self.names.get(scope)?).to_owned();
            Some(Row { scope, name, ms })
        };
        Graph {
            rows: self.legend.iter().filter_map(row).collect(),
            frames: self.frames.iter().cloned().collect(),
        }
    }
}

/// The Profiler tab's frames between window frames.
#[derive(Debug, Default)]
pub(crate) struct ProfilerFeed {
    cpu: Series,
    gpu: Series,
    /// How long the GPU waited for the newest frame: no pass, so not in
    /// the graph; the header shows it.
    gpu_idle: Duration,
    periods: VecDeque<u64>,
    header: String,
    texts_at: Option<Instant>,
}

impl ProfilerFeed {
    /// Adds one presented frame.
    pub(super) fn sample(&mut self, s: &Sample) {
        self.cpu.push(
            s.host
                .iter()
                .chain(&s.record)
                .copied()
                .chain(std::iter::once(("submit, present", s.present_us))),
        );
        self.push_gpu(&s.gpu);
        if let Some(p) = s.period_us {
            if self.periods.len() >= FPS_FRAMES {
                self.periods.pop_front();
            }
            self.periods.push_back(p);
        }
    }

    /// Adds a frame's GPU passes, the wait before it kept apart.
    fn push_gpu(&mut self, phases: &[(&'static str, u64)]) {
        let (idle, passes): (Vec<_>, Vec<_>) = phases
            .iter()
            .copied()
            .partition(|&(name, _)| name == IDLE_LABEL);
        self.gpu_idle = Duration::from_micros(idle.iter().map(|(_, us)| us).sum());
        self.gpu.push(passes.into_iter());
    }

    /// The header line: fps, CPU and GPU ms, and the GPU's wait.
    fn header(&self) -> String {
        let n = u64::try_from(self.periods.len()).unwrap_or(0);
        let mean = self.periods.iter().sum::<u64>().checked_div(n).unwrap_or(0);
        #[allow(clippy::cast_precision_loss, reason = "microseconds")]
        let fps = if mean == 0 {
            0.0
        } else {
            1_000_000.0 / mean as f32
        };
        format!(
            "{fps:.0} fps    CPU {:.2} ms    GPU {:.2} ms    GPU idle {:.2} ms",
            self.cpu.last_total(),
            self.gpu.last_total(),
            self.gpu_idle.as_secs_f64() * 1000.0
        )
    }
}

impl ProfilerFeed {
    /// The graphs as they stand; the header and the legend's numbers move on
    /// at most every [`TEXT_EVERY`] (`true` then).
    pub(super) fn view(&mut self) -> (ProfilerView, bool) {
        let now = Instant::now();
        let texts = self
            .texts_at
            .is_none_or(|at| now.saturating_duration_since(at) >= TEXT_EVERY);
        if texts {
            self.texts_at = Some(now);
            self.header = self.header();
            self.cpu.settle();
            self.gpu.settle();
        }
        let view = ProfilerView {
            header: self.header.clone(),
            cpu: self.cpu.graph(),
            gpu: self.gpu.graph(),
        };
        (view, texts)
    }

    /// The shot page: [`FRAMES`] synthetic frames shaped like a 214476
    /// crowd frame (the numbers are invented).
    pub(super) fn fill_shot(&mut self) {
        *self = Self::default();
        let cpu = [
            ("gw prelude", 0.05),
            ("world input", 0.1),
            ("chrome input", 0.05),
            ("load", 0.2),
            ("egui", 0.1),
            ("steer+world ui input", 0.15),
            ("walk+world+camera", 0.3),
            ("scene (props, agents)", 2.2),
            ("world ui+sound", 1.1),
            ("ui draw", 0.4),
            ("ui viewports", 0.1),
            ("shadow", 0.7),
            ("world", 1.1),
            ("UI uploads", 0.05),
            ("UI", 0.2),
            ("pick, readback", 0.02),
            ("build", 0.6),
            ("submit, present", 0.9),
        ];
        let gpu = [
            (IDLE_LABEL, 2.1),
            ("UI uploads", 0.01),
            ("shadow", 0.6),
            ("shadow transmit", 0.1),
            ("shadow agent silhouettes", 0.12),
            ("shadow contact prepass", 0.15),
            ("shadow contact march", 0.2),
            ("shadow AO (GTAO)", 0.9),
            ("fires' shadows", 0.08),
            ("env probe: 2-5 faces", 0.25),
            ("env probe: fade", 0.03),
            ("water reflection", 0.4),
            ("terrain", 0.7),
            ("world bands 1-3", 1.2),
            ("sky", 0.06),
            ("band 4, rings, water", 0.35),
            ("world bands 5-16", 0.9),
            ("world scene pass, to OIT", 0.05),
            ("OIT depth copy", 0.04),
            ("OIT pair draws", 0.3),
            ("OIT composite", 0.11),
            ("air fog", 0.22),
            ("glow", 0.13),
            ("markers, post", 0.17),
            ("resolve, FXAA", 0.14),
            ("UI", 0.28),
        ];
        for i in 0..FRAMES {
            #[allow(clippy::cast_precision_loss, reason = "300 frames")]
            let wave = 1.0 + 0.25 * ((i as f32) * 0.11).sin() + if i % 47 == 0 { 0.8 } else { 0.0 };
            let us = |ms: f32| {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a positive ms"
                )]
                let v = (ms * wave * 1000.0) as u64;
                v
            };
            self.cpu.push(cpu.iter().map(|&(n, ms)| (n, us(ms))));
            self.push_gpu(&gpu.map(|(n, ms)| (n, us(ms))));
            self.periods.push_back(7_000);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The GPU's wait for a frame is no pass: not in the graph nor in the
    /// GPU total, but a number of its own. Fails when the phases are pushed as
    /// they come (a third scope, a GPU total of 21.50).
    #[test]
    fn the_gpus_wait_is_not_in_its_graph() {
        let mut feed = ProfilerFeed::default();
        feed.sample(&Sample {
            period_us: Some(25_000),
            host: vec![("world", 3_000)],
            record: Vec::new(),
            present_us: 500,
            gpu: vec![(IDLE_LABEL, 20_000), ("terrain", 1_000), ("UI", 500)],
        });
        let (view, _) = feed.view();
        let row = |scope, name: &str, ms| Row {
            scope,
            name: name.to_owned(),
            ms,
        };
        assert_eq!(view.gpu.rows, [row(0, "terrain", 1.0), row(1, "UI", 0.5)]);
        assert_eq!(view.gpu.frames, [[1.0, 0.5]]);
        assert_eq!(
            view.header,
            "40 fps    CPU 3.50 ms    GPU 1.50 ms    GPU idle 20.00 ms"
        );
    }

    /// The legend lists the dearest scope first and gives each its average;
    /// two that cost about the same keep their places. Fails when sorted at
    /// every step.
    #[test]
    fn the_legend_is_sorted_and_steady() {
        let mut series = Series::default();
        let mut after = |frame: [(&'static str, u64); 3]| {
            series.frames.clear();
            series.push(frame.into_iter());
            series.push(frame.map(|(name, us)| (name, us * 3)).into_iter());
            series.settle();
            series.legend.clone()
        };
        let first = after([("sky", 100), ("glow", 1_000), ("water", 1_010)]);
        assert_eq!(first, [(2, 2.02), (1, 2.0), (0, 0.2)]);
        let near = after([("sky", 100), ("glow", 1_020), ("water", 1_000)]);
        assert_eq!(near, [(2, 2.0), (1, 2.04), (0, 0.2)]);
        let far = after([("sky", 4_000), ("glow", 1_020), ("water", 1_000)]);
        assert_eq!(far, [(0, 8.0), (1, 2.04), (2, 2.0)]);
    }
}
