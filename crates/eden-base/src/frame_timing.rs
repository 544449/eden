//! `EDEN_FRAME_TIMING=<file>`: one line of numbers per presented frame.
//!
//! Appends, one line per frame:
//!
//! ```text
//! f=<n> wall_ms=<since the first frame> frame_ms=<the frame, host side> acquire_ms=<> record_ms=<> present_ms=<>
//!   pipes_load=<built this frame at load> pipes_record=<built inside this frame's record> build_ms=<spent building>
//!   record_waits=<records that waited on another thread's build> record_wait_ms=<their wait>
//!   record_build_ms=<of record_ms, vulkano's build()> [gate_ms=<wait for the previous frame's GPU>]
//!   [cpu_<stage>_ms=<> ...]
//!   [cpu_record_<pass>_ms=<> ...] [gpu_<pass>_ms=<> ... gpu_total_ms=<>] [agents=<drawn>]
//!   [runs_kept=<world untracked runs executed from the last frame's lists> runs_recorded=<>]
//! ```
//!
//! (one line in the file). `frame_ms` is the host's whole `frame` call; the
//! three phases are `eden_render::FramePhases` of the present inside it. The
//! `cpu_` columns are the host's stages in order (the map view's
//! [`FrameSplit`] plus the props' and agents' shares of them); the
//! `cpu_record_` columns split `record_ms` by pass
//! (`eden_render::WindowUi::last_cpu_phases`, the last is `build`). The
//! `gpu_` columns are the renderer's GPU timestamps
//! (`eden_render::gpu_timing`), one per pass, of the last frame whose stamps
//! were read (the frame before under `frames_in_flight` 2). The
//! pipeline columns are differences of `eden_render::PipelineStats` between
//! two frames, so a load between frames lands in the next frame's line: a
//! non-zero `pipes_record` or `record_waits` is a pipeline stall inside a
//! record.
//!
//! `EDEN_FRAME_TIMING=1` writes no file: each frame over [`SLOW_FRAME`] is a
//! `report` line with its host stages in order (the map view's
//! [`FrameSplit`]), the agent view's split ([`AgentStages`]) and the
//! renderer's phases ([`FrameTiming::slow_frame`]).
//!
//! Numbers only: no path, name or string from the archive is written.
//! A file that will not open or write is reported once and the instrument
//! turns itself off; it never fails the frame.
//!
//! Eden-original.

use std::fs::File;
use std::io::{BufWriter, Write as _};
use std::time::{Duration, Instant};

use eden_render::{CpuPhase, FramePhases, PipelineStats, gpu_timing::GpuPhase};
use eden_ui::game::work::{self, Work};

/// The GPU's busy time of one frame: every stamped pass but the idle gap
/// before it (`gpu_timing::IDLE_LABEL`).
fn gpu_busy(gpu: &[GpuPhase]) -> Duration {
    gpu.iter()
        .filter(|(label, _)| *label != eden_render::gpu_timing::IDLE_LABEL)
        .map(|(_, d)| *d)
        .sum()
}

/// The environment variable naming the output file.
pub const FRAME_TIMING_ENV: &str = "EDEN_FRAME_TIMING";

/// The open timing file and what the previous frame's line read.
#[derive(Debug)]
pub struct FrameTiming {
    /// The file; `None` in the slow-frame mode (`EDEN_FRAME_TIMING=1`).
    out: Option<BufWriter<File>>,
    frame: u64,
    first: Option<Instant>,
    last: PipelineStats,
    /// The swapchain line last reported ([`FrameTiming::swapchain`]).
    swapchain: Option<String>,
    /// The agents this frame drew ([`FrameTiming::agents`]), its line's
    /// `agents=` column.
    agents: Option<usize>,
    /// The world pass's untracked runs this frame, kept and recorded
    /// ([`FrameTiming::runs`]), its line's `runs_kept=` / `runs_recorded=`.
    runs: Option<(usize, usize)>,
}

/// Where the agent view's frame time went (`EDEN_FRAME_TIMING=1`'s slow-frame
/// split): the walk + world step + camera, the clicks' and hover's pick, the
/// model sync (loads and uploads), and the pose of every drawn agent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AgentStages {
    /// `agent_view::Live::advance_frame`: walk keys, the world's step, the camera.
    pub advance: std::time::Duration,
    /// The clicks, the pointer's ground and the hover's pick.
    pub pick: std::time::Duration,
    /// The drawn set's sync with the world (model loads, uploads).
    pub sync: std::time::Duration,
    /// Effects, the world's animation step and every agent's pose (the
    /// footsteps included).
    pub pose: std::time::Duration,
    /// Of [`Self::pose`]: the footsteps (prints and their sounds).
    pub footsteps: std::time::Duration,
    /// Of [`Self::pose`], the world's animation step
    /// (`advance_on`), the posing jobs (`map_on`), their serial apply into
    /// the scene, and of the step its serial links' part.
    pub pose_parts: [std::time::Duration; 4],
    /// The agents the latest pose drew (the frame file's `agents=`).
    pub drawn: usize,
}

/// One frame's CPU columns: the host's stages, then the record's passes.
pub type CpuColumns<'a> = (&'a [CpuPhase], &'a [CpuPhase]);

/// `EDEN_FRAME_TIMING=1`: no file; every frame over [`SLOW_FRAME`] is
/// reported with its stage split ([`FrameSplit`]).
const SLOW_MODE: &str = "1";

/// A frame longer than this is reported in the slow-frame mode: 20 ms, a
/// frame past 50 Hz (the click-to-move stutter).
pub const SLOW_FRAME: Duration = Duration::from_millis(20);

/// A part of a stage: the stage, the part ([`work::part`]), and its time.
pub type PartTime = ((&'static str, &'static str), Duration);

/// One frame's host-side stages, in the order they ran: each mark is the time
/// since the previous one (the first since the frame began).
#[derive(Debug)]
pub struct FrameSplit {
    at: Instant,
    marks: Vec<(&'static str, Duration)>,
    /// What the interface did in each of the marks' stages.
    work: Vec<Work>,
    /// Every part of them.
    parts: Vec<PartTime>,
    /// The same marks as Tracy zones (`eden_render::profile`).
    stages: eden_render::profile::Stages,
}

impl FrameSplit {
    /// A split starting at `began`.
    pub fn start(began: Instant) -> Self {
        work::take();
        Self {
            at: began,
            marks: Vec::new(),
            work: Vec::new(),
            parts: Vec::new(),
            stages: eden_render::profile::Stages::start(),
        }
    }

    /// The stage `name` ended now (the stall watchdog's mark too,
    /// `crate::frame_watch`).
    pub fn mark(&mut self, name: &'static str) {
        crate::frame_watch::mark(name);
        let now = Instant::now();
        self.marks
            .push((name, now.saturating_duration_since(self.at)));
        work::parts(|parts| {
            let of_stage = |&(part, took)| ((name, part), took);
            self.parts.extend(parts.iter().map(of_stage));
        });
        self.work.push(work::take());
        self.at = now;
        self.stages.mark(name);
    }

    /// The stages so far, in order.
    pub fn marks(&self) -> &[CpuPhase] {
        &self.marks
    }

    /// The stages' parts so far, in order.
    pub fn parts(&self) -> &[PartTime] {
        &self.parts
    }

    /// The stages so far, the longest first, each with what the interface did
    /// in it.
    pub fn longest(&self) -> Vec<(CpuPhase, Work)> {
        let stages = self.marks.iter().copied().zip(self.work.iter().copied());
        let mut stages: Vec<_> = stages.collect();
        stages.sort_by_key(|&((_, took), _)| std::cmp::Reverse(took));
        stages
    }

    /// A split of the given stages.
    #[cfg(any(test, feature = "test-support"))]
    pub fn of(stages: &[(CpuPhase, Work)]) -> Self {
        let mut split = Self::start(Instant::now());
        (split.marks, split.work) = stages.iter().copied().unzip();
        split
    }
}

impl FrameTiming {
    /// The instrument when [`FRAME_TIMING_ENV`] names a file that opens for
    /// appending, or is `1` (the slow-frame mode); `None` otherwise (reported
    /// when the open fails).
    pub fn from_env() -> Option<Self> {
        let path = std::env::var_os(FRAME_TIMING_ENV)?;
        if path == SLOW_MODE {
            crate::report(&format_args!(
                "{FRAME_TIMING_ENV}=1: every frame over {} ms is reported with its stage split",
                SLOW_FRAME.as_millis()
            ));
            return Some(Self {
                out: None,
                frame: 0,
                first: None,
                last: PipelineStats::default(),
                swapchain: None,
                agents: None,
                runs: None,
            });
        }
        match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            Ok(file) => Some(Self {
                out: Some(BufWriter::new(file)),
                frame: 0,
                first: None,
                last: PipelineStats::default(),
                swapchain: None,
                agents: None,
                runs: None,
            }),
            Err(error) => {
                crate::report(&format_args!(
                    "{FRAME_TIMING_ENV}: the timing file will not open ({error}); no frame timing"
                ));
                None
            }
        }
    }

    /// Starts the pipeline columns from `stats`: a host on a kept device
    /// (`eden-cli`'s `shell`) does not report the last host's pipeline builds in
    /// its first frame's line.
    pub const fn since(&mut self, stats: PipelineStats) {
        self.last = stats;
    }

    /// Appends the line for one presented frame. Returns `false` when the
    /// file stopped taking writes, and the caller drops the instrument.
    pub fn frame(
        &mut self,
        began: Instant,
        phases: (FramePhases, &[GpuPhase], CpuColumns<'_>),
        stats: PipelineStats,
    ) -> bool {
        let first = *self.first.get_or_insert(began);
        self.frame = self.frame.saturating_add(1);
        let line = line(
            self.frame,
            (began.duration_since(first), began.elapsed()),
            phases,
            &self.last,
            &stats,
        );
        let line = with_count(line, "agents", self.agents.take());
        let runs = self.runs.take();
        let line = with_count(line, "runs_kept", runs.map(|(kept, _)| kept));
        let line = with_count(line, "runs_recorded", runs.map(|(_, recorded)| recorded));
        self.last = stats;
        let Some(out) = self.out.as_mut() else {
            return true;
        };
        let written = out.write_all(line.as_bytes()).and_then(|()| out.flush());
        if let Err(error) = written {
            crate::report(&format_args!(
                "{FRAME_TIMING_ENV}: the timing file stopped taking writes ({error}); \
                 frame timing is off"
            ));
            return false;
        }
        true
    }
}

impl FrameTiming {
    /// The agents the next [`FrameTiming::frame`] line drew.
    pub const fn agents(&mut self, drawn: usize) {
        self.agents = Some(drawn);
    }

    /// The world pass's untracked runs the next [`FrameTiming::frame`] line
    /// executed from the last frame's lists and recorded
    /// (`eden_render::RecordStats::runs_kept` / `runs_recorded`).
    pub const fn runs(&mut self, kept: usize, recorded: usize) {
        self.runs = Some((kept, recorded));
    }

    /// Reports the window's swapchain
    /// (`eden_render::WindowUi::swapchain_description`: extent, present mode,
    /// images, frames in flight) on the first frame and whenever it changes,
    /// so a timing file can be read against it.
    pub fn swapchain(&mut self, description: String) {
        if self.swapchain.as_ref() != Some(&description) {
            crate::report(&format_args!("{FRAME_TIMING_ENV}: swapchain {description}"));
            self.swapchain = Some(description);
        }
    }

    /// The slow-frame mode's report for one presented frame: when the frame
    /// (begun at `began`) took over [`SLOW_FRAME`], one line with the host's
    /// stages (`split`), the agent view's (`agents`) and the renderer's
    /// phases. Nothing in the file mode.
    pub fn slow_frame(
        &self,
        began: Instant,
        split: &FrameSplit,
        agents: AgentStages,
        (phases, gpu): (FramePhases, &[GpuPhase]),
    ) {
        let took = began.elapsed();
        if self.out.is_some() || took <= SLOW_FRAME {
            return;
        }
        crate::report(&format_args!(
            "{}",
            slow_line(self.frame, took, split, agents, (phases, gpu))
        ));
    }
}

/// The slow-frame line. Pure, so the format is tested without a window.
fn slow_line(
    frame: u64,
    took: Duration,
    split: &FrameSplit,
    agents: AgentStages,
    (phases, gpu): (FramePhases, &[GpuPhase]),
) -> String {
    let stages: Vec<String> = split
        .marks
        .iter()
        .map(|(name, d)| format!("{name} {:.2}", ms(*d)))
        .collect();
    let line = format!(
        "slow frame f={frame} {:.2} ms: {} | agents: advance {:.2}, pick {:.2}, sync {:.2}, pose \
         {:.2} (footsteps {:.2}) | render: acquire {:.2}, record {:.2} (build {:.2}), present \
         {:.2}",
        ms(took),
        stages.join(", "),
        ms(agents.advance),
        ms(agents.pick),
        ms(agents.sync),
        ms(agents.pose),
        ms(agents.footsteps),
        ms(phases.acquire),
        ms(phases.record),
        ms(phases.build),
        ms(phases.submit_and_wait),
    );
    // The renderer's GPU stamps (`eden_render::gpu_timing`): an earlier
    // frame's under `frames_in_flight` 2.
    if gpu.is_empty() {
        return line;
    }
    let passes: Vec<String> = gpu
        .iter()
        .map(|(name, d)| format!("{name} {:.2}", ms(*d)))
        .collect();
    let total = gpu_busy(gpu);
    format!("{line} | gpu {:.2}: {}", ms(total), passes.join(", "))
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// One frame's line. Pure, so the format is tested without a window.
fn line(
    frame: u64,
    (since_first, took): (Duration, Duration),
    (phases, gpu, (host, record)): (FramePhases, &[GpuPhase], CpuColumns<'_>),
    before: &PipelineStats,
    now: &PipelineStats,
) -> String {
    let cpu_columns: String = host
        .iter()
        .map(|(name, d)| format!(" cpu_{}_ms={:.2}", column_key(name), ms(*d)))
        .chain(
            record
                .iter()
                .map(|(name, d)| format!(" cpu_record_{}_ms={:.2}", column_key(name), ms(*d))),
        )
        .collect();
    let mut gpu_columns: Vec<String> = gpu
        .iter()
        .map(|(name, d)| format!(" gpu_{}_ms={:.2}", column_key(name), ms(*d)))
        .collect();
    if !gpu.is_empty() {
        let total = gpu_busy(gpu);
        gpu_columns.push(format!(" gpu_total_ms={:.2}", ms(total)));
    }
    let gpu_columns = gpu_columns.concat();
    // The render's wait for the previous frame's GPU (zero,
    // and not written, under `frames_in_flight` 1).
    let gate = if phases.gate.is_zero() {
        String::new()
    } else {
        format!(" gate_ms={:.2}", ms(phases.gate))
    };
    format!(
        "f={frame} wall_ms={:.1} frame_ms={:.2} acquire_ms={:.2} record_ms={:.2} present_ms={:.2} \
         pipes_load={} pipes_record={} build_ms={:.2} record_waits={} record_wait_ms={:.2} \
         record_build_ms={:.2}{gate}{cpu_columns}{gpu_columns}\n",
        ms(since_first),
        ms(took),
        ms(phases.acquire),
        ms(phases.record),
        ms(phases.submit_and_wait),
        now.at_load.saturating_sub(before.at_load),
        now.in_record.saturating_sub(before.in_record),
        (now.build_ms - before.build_ms).max(0.0),
        now.record_waits.saturating_sub(before.record_waits),
        (now.record_wait_ms - before.record_wait_ms).max(0.0),
        ms(phases.build),
    )
}

/// `line` with ` <key>=<count>` before its newline; `line` unchanged for
/// `None`.
fn with_count(mut line: String, key: &str, count: Option<usize>) -> String {
    if let Some(count) = count {
        let end = line.strip_suffix('\n').map_or(line.len(), str::len);
        line.insert_str(end, &format!(" {key}={count}"));
    }
    line
}

/// A GPU pass label as a column name: lower-case letters and digits, every
/// other run as one `_` ("band 4, rings, water" -> `band_4_rings_water`).
fn column_key(label: &str) -> String {
    let mut key = String::with_capacity(label.len());
    for c in label.chars() {
        if c.is_ascii_alphanumeric() {
            key.push(c.to_ascii_lowercase());
        } else if !key.is_empty() && !key.ends_with('_') {
            key.push('_');
        }
    }
    key.trim_end_matches('_').to_owned()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use eden_render::{FramePhases, PipelineStats};

    use super::{AgentStages, line, with_count};

    /// **A frame that drew agents ends its line with their count**, one
    /// that did not keeps its line. Catches the count lost, or written after
    /// the newline (a line of its own).
    #[test]
    fn the_agent_count_closes_the_line() {
        assert_eq!(
            with_count("f=1 frame_ms=2.00\n".to_owned(), "agents", Some(150)),
            "f=1 frame_ms=2.00 agents=150\n"
        );
        assert_eq!(
            with_count("f=1 frame_ms=2.00\n".to_owned(), "agents", None),
            "f=1 frame_ms=2.00\n"
        );
    }

    #[test]
    fn a_line_carries_the_phases_and_this_frames_builds_only() {
        let before = PipelineStats {
            at_load: 16,
            in_record: 2,
            reused: 5,
            build_ms: 500.0,
            record_waits: 1,
            record_wait_ms: 4.0,
            in_background: 0,
            last_in_record: "",
        };
        let now = PipelineStats {
            at_load: 17,
            in_record: 3,
            reused: 9,
            build_ms: 532.5,
            record_waits: 2,
            record_wait_ms: 10.5,
            in_background: 0,
            last_in_record: "",
        };
        let phases = FramePhases {
            gate: Duration::ZERO,
            acquire: Duration::from_micros(250),
            record: Duration::from_millis(4),
            build: Duration::from_millis(1),
            submit_and_wait: Duration::from_millis(2),
        };
        let text = line(
            3,
            (Duration::from_millis(40), Duration::from_millis(7)),
            (phases, &[], (&[], &[])),
            &before,
            &now,
        );
        assert_eq!(
            text,
            "f=3 wall_ms=40.0 frame_ms=7.00 acquire_ms=0.25 record_ms=4.00 present_ms=2.00 \
             pipes_load=1 pipes_record=1 build_ms=32.50 record_waits=1 record_wait_ms=6.50 \
             record_build_ms=1.00\n"
        );
        let gpu = [
            ("shadow", Duration::from_millis(3)),
            ("band 4, rings, water", Duration::from_millis(1)),
        ];
        let text = line(
            3,
            (Duration::from_millis(40), Duration::from_millis(7)),
            (phases, &gpu, (&[], &[])),
            &before,
            &now,
        );
        assert!(text.ends_with(
            " record_build_ms=1.00 gpu_shadow_ms=3.00 gpu_band_4_rings_water_ms=1.00 \
             gpu_total_ms=4.00\n"
        ));
        // The host's stages, then the record's passes, before the GPU's.
        let host = [
            ("scene (props, agents)", Duration::from_millis(5)),
            ("prop effects", Duration::from_micros(3500)),
        ];
        let record = [
            ("water reflection", Duration::from_millis(2)),
            ("build", Duration::from_millis(1)),
        ];
        let text = line(
            3,
            (Duration::from_millis(40), Duration::from_millis(7)),
            (phases, &gpu[..1], (&host, &record)),
            &before,
            &now,
        );
        assert!(text.ends_with(
            " record_build_ms=1.00 cpu_scene_props_agents_ms=5.00 cpu_prop_effects_ms=3.50 \
             cpu_record_water_reflection_ms=2.00 cpu_record_build_ms=1.00 gpu_shadow_ms=3.00 \
             gpu_total_ms=3.00\n"
        ));
    }

    /// The slow-frame line: the host's stages in order, the agent view's,
    /// then the renderer's phases.
    #[test]
    fn a_slow_frame_line_names_each_stage() {
        let ms = Duration::from_millis;
        let none = super::Work::default();
        let split = super::FrameSplit::of(&[(("ui", ms(2)), none), (("walk", ms(3)), none)]);
        let agents = AgentStages {
            advance: ms(1),
            pick: ms(4),
            sync: ms(5),
            pose: ms(6),
            footsteps: ms(2),
            drawn: 0,
            ..Default::default()
        };
        let phases = FramePhases {
            gate: Duration::ZERO,
            acquire: ms(1),
            record: ms(7),
            build: ms(3),
            submit_and_wait: ms(8),
        };
        assert_eq!(
            super::slow_line(9, ms(25), &split, agents, (phases, &[])),
            "slow frame f=9 25.00 ms: ui 2.00, walk 3.00 | agents: advance 1.00, pick 4.00, sync \
             5.00, pose 6.00 (footsteps 2.00) | render: acquire 1.00, record 7.00 (build 3.00), \
             present 8.00"
        );
        let gpu = [("shadow", ms(2)), ("world", ms(5))];
        assert!(
            super::slow_line(9, ms(25), &split, agents, (phases, &gpu))
                .ends_with(" | gpu 7.00: shadow 2.00, world 5.00")
        );
    }
}
