//! The window's frame-time histogram: p50 / p99 / max over the last
//! [`WINDOW`], the worst frame and what it spent its time on. A log line every
//! [`TICK`] while frames are presented, and the triage report's lines.
//!
//! Eden's frame-cost recorder: it keeps the last [`WINDOW`] of frames and
//! names the worst one per tick (one line, not one per frame), with its three
//! heaviest top-level stages. The stages are Eden's (`eden_render::FramePhases`),
//! and a pipeline built inside the frame's record is named as its cause.
//!
//! A long frame ([`LONG`]) has a line of its own that names what held it
//! ([`long_line`]): the longest stages, each with the window or step in it, or
//! the record's longest passes. The names are authored ones, never a player's
//! or a text of the game.
//!
//! A frame in which memory was taken from the driver or given back is named
//! with the size ([`memory_line`]), in its long line or in a line of its own.
//!
//! Always on in the window (the numbers are a few per frame); the per-frame
//! file is `EDEN_FRAME_TIMING` (`frame_timing`).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use eden_render::{CpuPhase, FramePhases, MemoryStats, PipelineStats};
use eden_ui::game::work::Work;

use crate::bug_report::machine;
use crate::frame_timing::FrameSplit;

mod shares;

/// How far back the histogram reaches.
const WINDOW: Duration = Duration::from_secs(10);
/// How often the log line is written.
const TICK: Duration = Duration::from_secs(10);
/// A frame over this is counted as slow.
const SLOW_MS: f32 = 50.0;
/// The host's stages before the render, or the record, over this make a frame
/// a long one.
const LONG: Duration = Duration::from_millis(100);
/// The most long frames' lines the log takes in a [`TICK`], and the most lines
/// of other frames' memory.
const LONG_LOGGED: usize = 3;
/// The stages or passes a line names, the longest ones.
const NAMED: usize = 3;
/// The long frames the report shows, the last ones.
const LONG_KEPT: usize = 8;

/// One presented frame.
#[derive(Debug, Clone, Copy)]
struct Sample {
    at: Instant,
    /// The host's whole frame, ms.
    ms: f32,
    phases: FramePhases,
    /// Pipelines built inside this frame's record, and at a load in it.
    in_record: u64,
    at_load: u64,
    /// Records that waited on another thread's build, this frame.
    waits: u64,
    /// [`PipelineStats::last_in_record`] after this frame.
    builder: &'static str,
    /// The device memory taken and freed since the frame before.
    memory: MemoryStats,
    /// The previous frame's tick work (its line and the cache save's
    /// start), which ran after that frame's sample: counted in this `ms`.
    tick: Duration,
}

/// What a frame's phases do not tell and [`long_line`] reads.
#[derive(Debug)]
pub(crate) struct FrameDetail<'a> {
    /// The host's stages up to the render.
    pub(crate) split: &'a FrameSplit,
    /// The record's passes.
    pub(crate) passes: &'a [CpuPhase],
    /// The interface textures sent to the renderer: how many, and their bytes.
    pub(crate) sent: (usize, usize),
    /// The card's passes of the last frame it timed; empty while it times
    /// none.
    pub(crate) gpu: &'a [CpuPhase],
}

/// The last [`WINDOW`] of frames.
#[derive(Debug, Default)]
pub(crate) struct FrameStats {
    frames: VecDeque<Sample>,
    /// The same frames' processor and card parts.
    shares: shares::Shares,
    last: PipelineStats,
    last_memory: MemoryStats,
    tick: Option<Instant>,
    /// The latest tick's own work, owed to the next sample.
    tick_work: Duration,
    /// The last [`LONG_KEPT`] long frames' lines.
    long: VecDeque<(Instant, String)>,
    /// The long frames since the last tick.
    long_since_tick: usize,
    /// The other frames' memory lines since the last tick.
    memory_since_tick: usize,
}

/// p50, p99 and max of `ms` (sorted here), ms.
fn spread(ms: &mut [f32]) -> (f32, f32, f32) {
    ms.sort_by(f32::total_cmp);
    let at = |q: f32| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "an index into a few hundred frames"
        )]
        let i = ((ms.len().saturating_sub(1)) as f32 * q).round() as usize;
        ms.get(i).copied().unwrap_or(0.0)
    };
    (at(0.5), at(0.99), at(1.0))
}

fn ms_of(duration: Duration) -> f32 {
    duration.as_secs_f32() * 1000.0
}

/// One stage of a long frame: its longest part, and the texts made in it.
fn stage_text(((stage, took), work): (CpuPhase, Work)) -> String {
    let mut inside = Vec::new();
    if let Some((name, took)) = work.longest {
        inside.push(format!("in it \"{name}\" {:.1} ms", ms_of(took)));
    }
    if work.layouts > 0 || work.bands > 0 {
        inside.push(format!(
            "{} text layout(s) made, {} text band(s) baked",
            work.layouts, work.bands
        ));
    }
    let inside = if inside.is_empty() {
        String::new()
    } else {
        format!(" ({})", inside.join(", "))
    };
    format!("\"{stage}\" {:.1} ms{inside}", ms_of(took))
}

/// What held a long frame of `ms`: the host's [`NAMED`] longest stages
/// ([`stage_text`]), when the stages before the render took over [`LONG`]; the
/// record's longest passes, when the record did. `None` for any other frame.
fn long_line(ms: f32, record: Duration, detail: &FrameDetail<'_>) -> Option<String> {
    let before: Duration = detail.split.marks().iter().map(|&(_, took)| took).sum();
    let mut held = Vec::new();
    if before > LONG {
        let stages = detail.split.longest().into_iter().take(NAMED);
        let stages: Vec<String> = stages.map(stage_text).collect();
        held.push(format!(
            "{:.1} ms before the render, longest {}",
            ms_of(before),
            stages.join(", ")
        ));
    }
    if record > LONG && !detail.passes.is_empty() {
        let mut passes = detail.passes.to_vec();
        passes.sort_by_key(|&(_, took)| std::cmp::Reverse(took));
        let passes: Vec<String> = passes
            .iter()
            .take(NAMED)
            .map(|&(pass, took)| format!("\"{pass}\" {:.1} ms", ms_of(took)))
            .collect();
        let (count, bytes) = detail.sent;
        held.push(format!(
            "{:.1} ms record, longest {}, {count} interface texture(s) sent, {} KB",
            ms_of(record),
            passes.join(", "),
            bytes.div_ceil(1024)
        ));
    }
    (!held.is_empty()).then(|| format!("{ms:.1} ms: {}", held.join("; ")))
}

/// The device memory a frame took and gave back, and how long that took on
/// whichever thread; `None` when it did neither.
fn memory_line(memory: MemoryStats) -> Option<String> {
    let MemoryStats {
        taken,
        taken_bytes,
        freed,
        freed_bytes,
        took,
    } = memory;
    (taken > 0 || freed > 0).then(|| {
        format!(
            "device memory: {taken} block(s) taken, {} MiB, {freed} freed, {} MiB, in {:.1} ms",
            taken_bytes.div_ceil(1 << 20),
            freed_bytes.div_ceil(1 << 20),
            ms_of(took)
        )
    })
}

impl Sample {
    /// What this frame spent its time on: its largest phase, and the
    /// pipeline work inside it.
    #[allow(clippy::format_push_string, reason = "a one-off report line")]
    fn cause(&self) -> String {
        let phases = [
            ("wait for the previous frame's GPU", ms_of(self.phases.gate)),
            ("acquire", ms_of(self.phases.acquire)),
            ("record", ms_of(self.phases.record)),
            (
                "submit + present + fence",
                ms_of(self.phases.submit_and_wait),
            ),
            ("the previous frame's tick", ms_of(self.tick)),
        ];
        let other = self.ms - phases.iter().map(|&(_, ms)| ms).sum::<f32>();
        let (name, ms) = phases
            .into_iter()
            .chain(std::iter::once(("host outside the render", other)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or(("nothing", 0.0));
        let mut cause = format!("{:.1} ms, largest {name} {ms:.1} ms", self.ms);
        if self.in_record > 0 {
            cause.push_str(&format!(
                "; {} pipeline(s) built inside the record (the latest by {})",
                self.in_record, self.builder
            ));
        }
        if self.waits > 0 {
            cause.push_str(&format!("; {} record(s) waited on a build", self.waits));
        }
        if self.at_load > 0 {
            cause.push_str(&format!("; a load: {} pipeline(s) built", self.at_load));
        }
        if let Some(memory) = memory_line(self.memory) {
            cause.push_str(&format!("; {memory}"));
        }
        cause
    }
}

impl FrameStats {
    /// Records one presented frame that began at `began`; writes the log line
    /// (and starts a pipeline cache save when one is due) once per [`TICK`].
    /// That work runs after this frame's sample, so it is counted in the next
    /// frame's (a cache save hidden there held the window every tick). A long
    /// frame's line ([`long_line`]) is written at once.
    pub(crate) fn frame(
        &mut self,
        began: Instant,
        phases: FramePhases,
        (stats, memory): (PipelineStats, MemoryStats),
        detail: &FrameDetail<'_>,
    ) {
        let now = Instant::now();
        let tick_work = std::mem::take(&mut self.tick_work);
        let whole = now.duration_since(began).saturating_add(tick_work);
        self.shares.frame(
            (now, whole),
            phases,
            (detail.split.marks(), detail.split.parts(), detail.passes),
            detail.gpu,
        );
        let sample = Sample {
            at: now,
            ms: ms_of(whole),
            phases,
            in_record: stats.in_record.saturating_sub(self.last.in_record),
            at_load: stats.at_load.saturating_sub(self.last.at_load),
            waits: stats.record_waits.saturating_sub(self.last.record_waits),
            builder: stats.last_in_record,
            memory: memory.since(self.last_memory),
            tick: tick_work,
        };
        self.last = stats;
        self.last_memory = memory;
        self.frames.push_back(sample);
        while self
            .frames
            .front()
            .is_some_and(|old| now.duration_since(old.at) > WINDOW)
        {
            self.frames.pop_front();
        }
        let memory = memory_line(sample.memory);
        if let Some(mut line) = long_line(sample.ms, phases.record, detail) {
            if let Some(memory) = memory {
                line.push_str("; ");
                line.push_str(&memory);
            }
            if self.keep_long(now, &line) {
                crate::report(&format_args!("long frame: {line}"));
            }
        } else if let Some(memory) = memory {
            self.memory_since_tick = self.memory_since_tick.saturating_add(1);
            if self.memory_since_tick <= LONG_LOGGED {
                crate::report(&format_args!("frame of {:.1} ms: {memory}", sample.ms));
            }
        }
        let tick = *self.tick.get_or_insert(now);
        if now.duration_since(tick) >= TICK {
            self.tick = Some(now);
            self.long_since_tick = 0;
            self.memory_since_tick = 0;
            let work = Instant::now();
            if let Some(line) = self.summary() {
                crate::report(&format_args!("frames: {line}"));
            }
            let usage = machine::card_use();
            if crate::card_memory::CARD.went_over(usage) {
                let text = usage.map_or_default(machine::use_text);
                crate::report(&format_args!(
                    "the graphics card's memory: Eden uses {text}"
                ));
            }
            crate::pipeline_cache_file::save_in_background();
            self.tick_work = work.elapsed();
        }
    }

    /// Keeps a long frame's `line` for the report. Whether the log takes it
    /// too: the first [`LONG_LOGGED`] of a [`TICK`].
    fn keep_long(&mut self, now: Instant, line: &str) -> bool {
        self.long.push_back((now, line.to_owned()));
        if self.long.len() > LONG_KEPT {
            self.long.pop_front();
        }
        self.long_since_tick = self.long_since_tick.saturating_add(1);
        self.long_since_tick <= LONG_LOGGED
    }

    /// One line: the window's count, p50 / p99 / max and slow frames, then
    /// the worst frame's cause. `None` before any frame.
    fn summary(&self) -> Option<String> {
        let worst = self.frames.iter().max_by(|a, b| a.ms.total_cmp(&b.ms))?;
        let mut ms: Vec<f32> = self.frames.iter().map(|s| s.ms).collect();
        let (p50, p99, max) = spread(&mut ms);
        let slow = self.frames.iter().filter(|s| s.ms > SLOW_MS).count();
        let built: u64 = self.frames.iter().map(|s| s.in_record).sum();
        let tick = self.frames.iter().map(|s| s.tick).max().unwrap_or_default();
        Some(format!(
            "last {} s: {} frames, p50 {p50:.1} ms, p99 {p99:.1} ms, max {max:.1} ms, {slow} over \
             {SLOW_MS:.0} ms, {built} pipeline(s) built inside records, previous tick {:.1} ms; \
             worst: {}",
            WINDOW.as_secs(),
            self.frames.len(),
            ms_of(tick),
            worst.cause()
        ))
    }

    /// The triage report's lines (`triage`): the histogram, the processor's
    /// and the card's part of a frame, then the last long frames.
    pub(crate) fn report_lines(&self) -> Vec<String> {
        let frames = self.summary().map_or_else(
            || "frames   none presented yet".to_owned(),
            |line| format!("frames   {line}"),
        );
        let long = self.long.iter().map(|(at, line)| {
            let ago = at.elapsed().as_secs();
            format!("long     {ago} s before the report, {line}")
        });
        std::iter::once(frames)
            .chain(self.shares.lines())
            .chain(long)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// A long frame names what held it: the three longest stages, the longest
    /// first, each with the window in it and the texts made there, or the
    /// record's longest passes and the textures sent. Catches stages named in
    /// the frame's order, a fourth one, another stage's window or counts, and a
    /// line for a frame that was not long.
    #[test]
    fn a_long_frame_names_what_held_it() {
        let work = |name, took, layouts, bands| Work {
            longest: Some((name, ms(took))),
            layouts,
            bands,
        };
        let split = FrameSplit::of(&[
            (("gw events", ms(4)), work("StartMenu", 3, 7, 1)),
            (
                ("gw after input", ms(1390)),
                work("options window", 1385, 1650, 0),
            ),
            (("load", ms(12)), Work::default()),
            (("world ui+sound", ms(30)), work("Chat", 9, 20, 312)),
        ]);
        let passes = [
            ("shadow", ms(2)),
            ("UI uploads", ms(97)),
            ("scene atlases", ms(3)),
            ("world", ms(8)),
        ];
        let detail = FrameDetail {
            split: &split,
            passes: &passes,
            sent: (412, 5_300_000),
            gpu: &[],
        };
        let host = "1436.0 ms before the render, longest \"gw after input\" 1390.0 ms (in it \
                    \"options window\" 1385.0 ms, 1650 text layout(s) made, 0 text band(s) \
                    baked), \"world ui+sound\" 30.0 ms (in it \"Chat\" 9.0 ms, 20 text \
                    layout(s) made, 312 text band(s) baked), \"load\" 12.0 ms";
        let record = "110.0 ms record, longest \"UI uploads\" 97.0 ms, \"world\" 8.0 ms, \
                      \"scene atlases\" 3.0 ms, 412 interface texture(s) sent, 5176 KB";
        assert_eq!(
            long_line(1430.0, ms(5), &detail),
            Some(format!("1430.0 ms: {host}"))
        );
        assert_eq!(
            long_line(1540.0, ms(110), &detail),
            Some(format!("1540.0 ms: {host}; {record}"))
        );
        let split = FrameSplit::of(&[(("gw events", ms(100)), Work::default())]);
        let short = FrameDetail {
            split: &split,
            ..detail
        };
        assert_eq!(long_line(300.0, ms(100), &short), None);
        assert_eq!(
            long_line(300.0, ms(110), &short),
            Some(format!("300.0 ms: {record}"))
        );
    }

    /// The log takes the first few long frames of a tick, the report the last
    /// ones whether the log took them or not. Catches a log line for each frame
    /// of a long load, and a report without the frame just seen.
    #[test]
    fn the_log_takes_a_few_long_frames_and_the_report_the_last() {
        let mut stats = FrameStats::default();
        let now = Instant::now();
        let logged: Vec<bool> = (0..10)
            .map(|n| stats.keep_long(now, &format!("frame {n}")))
            .collect();
        assert_eq!(logged.iter().filter(|logged| **logged).count(), LONG_LOGGED);
        assert!(logged.iter().take(LONG_LOGGED).all(|logged| *logged));
        let lines = stats.report_lines();
        assert_eq!(lines.len(), LONG_KEPT + 1);
        assert_eq!(lines[0], "frames   none presented yet");
        assert!(lines[1].ends_with("frame 2"), "{}", lines[1]);
        assert!(lines[LONG_KEPT].ends_with("frame 9"));
    }

    /// A frame that took memory from the driver says how much, once, in its
    /// long line; one that took none says nothing of it. Catches the device's
    /// total told for every frame, and the size left out.
    #[test]
    fn a_frame_names_the_memory_it_took() {
        let mut stats = FrameStats::default();
        let split = FrameSplit::of(&[(("gw events", ms(150)), Work::default())]);
        let detail = FrameDetail {
            split: &split,
            passes: &[],
            sent: (0, 0),
            gpu: &[],
        };
        let mut memory = MemoryStats {
            taken: 9,
            taken_bytes: 900 << 20,
            freed: 0,
            freed_bytes: 0,
            took: ms(400),
        };
        let mut frame = |memory| {
            let pipelines = PipelineStats::default();
            stats.frame(
                Instant::now(),
                FramePhases::default(),
                (pipelines, memory),
                &detail,
            );
            stats.report_lines().pop().unwrap_or_default()
        };
        frame(memory);
        assert!(!frame(memory).contains("device memory"));
        memory.taken += 2;
        memory.taken_bytes += 28 << 20;
        memory.freed += 1;
        memory.freed_bytes += (12 << 20) + 1;
        memory.took += ms(36);
        let line = frame(memory);
        assert!(
            line.ends_with(
                "; device memory: 2 block(s) taken, 28 MiB, 1 freed, 13 MiB, in 36.0 ms"
            ),
            "{line}"
        );
    }

    /// A wait for the GPU is told as one, not as the host's work. Catches the
    /// gate left out of the phases.
    #[test]
    fn a_wait_for_the_gpu_is_not_the_hosts_work() {
        let phases = FramePhases {
            gate: ms(80),
            acquire: ms(1),
            record: ms(5),
            build: ms(1),
            submit_and_wait: ms(2),
        };
        let sample = Sample {
            at: Instant::now(),
            ms: 95.0,
            phases,
            in_record: 0,
            at_load: 0,
            waits: 0,
            builder: "",
            memory: MemoryStats::default(),
            tick: Duration::ZERO,
        };
        assert_eq!(
            sample.cause(),
            "95.0 ms, largest wait for the previous frame's GPU 80.0 ms"
        );
    }
}
