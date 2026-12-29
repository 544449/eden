//! The processor's and the graphics card's part of the last [`WINDOW`]'s
//! frames, with each part's longest passes, and the parts of the host's
//! stages: what a bug report of a slow game needs first. Summed by the second,
//! so a frame costs an addition per pass and part.
//!
//! Eden-original; no reference-project provenance.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use eden_render::{CpuPhase, FramePhases, gpu_timing::IDLE_LABEL};

use super::{NAMED, WINDOW, ms_of};
use crate::frame_timing::PartTime;

/// How much one sum holds.
const SECOND: Duration = Duration::from_secs(1);

/// A stage's parts under this mean are told as one.
const SMALL: Duration = Duration::from_micros(10);

/// The passes of some frames, each summed.
#[derive(Debug, Default)]
struct Passes<Name = &'static str>(Vec<(Name, Duration)>);

impl<Name: Copy + PartialEq + 'static> Passes<Name> {
    /// Adds one frame's passes. Each comes after the same one nearly always.
    fn add<'a>(&mut self, passes: impl Iterator<Item = &'a (Name, Duration)>) {
        let mut next = 0_usize;
        for &(name, took) in passes {
            let same = |held: &(Name, Duration)| held.0 == name;
            let at = if self.0.get(next).is_some_and(same) {
                next
            } else {
                self.0.iter().position(same).unwrap_or(self.0.len())
            };
            match self.0.get_mut(at) {
                Some((_, sum)) => *sum = sum.saturating_add(took),
                None => self.0.push((name, took)),
            }
            next = at.saturating_add(1);
        }
    }
}

impl Passes {
    /// `, longest "a" 1.0 ms, ...`: the [`NAMED`] longest, a frame's mean.
    fn longest(mut self, frames: u32) -> String {
        self.0.sort_by_key(|&(_, took)| std::cmp::Reverse(took));
        let named: Vec<String> = self
            .0
            .iter()
            .take(NAMED)
            .map(|&(name, took)| format!("\"{name}\" {:.1} ms", mean(took, frames)))
            .collect();
        if named.is_empty() {
            return String::new();
        }
        format!(", longest {}", named.join(", "))
    }
}

/// A line for each of `stages` that has `parts`, the longest stage first: a
/// frame's mean of the stage and of each part, the longest first.
fn part_lines(stages: &[CpuPhase], mut parts: Vec<PartTime>, frames: u32) -> Vec<String> {
    let mut stages = stages.to_vec();
    stages.sort_by_key(|&(_, took)| std::cmp::Reverse(took));
    parts.sort_by_key(|&(_, took)| std::cmp::Reverse(took));
    let line = |&(stage, took): &CpuPhase| {
        let own = parts.iter().filter(|((of, _), _)| *of == stage);
        let (told, small): (Vec<_>, Vec<_>) =
            own.partition(|(_, took)| *took >= SMALL.saturating_mul(frames));
        if told.is_empty() {
            return None;
        }
        let mut named: Vec<String> = told
            .iter()
            .map(|((_, part), took)| format!("\"{part}\" {:.2}", mean(*took, frames)))
            .collect();
        if !small.is_empty() {
            let all = small.iter().map(|(_, took)| *took).sum();
            named.push(format!("{} smaller {:.2}", small.len(), mean(all, frames)));
        }
        Some(format!(
            "work     \"{stage}\" {:.2} ms of a frame: {}",
            mean(took, frames),
            named.join(", ")
        ))
    };
    stages.iter().filter_map(line).collect()
}

/// `sum` over `frames`, ms.
#[expect(clippy::cast_precision_loss, reason = "a few thousand frames")]
fn mean(sum: Duration, frames: u32) -> f32 {
    ms_of(sum) / frames.max(1) as f32
}

/// Some frames' sums.
#[derive(Debug, Default)]
struct Sums {
    frames: u32,
    /// The frame without [`Self::waits`].
    cpu: Duration,
    /// The waits for the card and for the screen.
    waits: Duration,
    passes: Passes,
    /// The parts of the host's stages.
    parts: Passes<(&'static str, &'static str)>,
    /// The frames whose passes the card timed.
    timed: u32,
    gpu: Duration,
    gpu_passes: Passes,
}

/// The last [`WINDOW`], a sum a second, each with its first frame's time.
#[derive(Debug, Default)]
pub(super) struct Shares(VecDeque<(Instant, Sums)>);

impl Shares {
    /// One frame that ended `now` after `whole`: its `phases`, the host's
    /// stages and their parts, the record's passes, and the card's (empty
    /// while it times none).
    pub(super) fn frame(
        &mut self,
        (now, whole): (Instant, Duration),
        phases: FramePhases,
        (host, parts, record): (&[CpuPhase], &[PartTime], &[CpuPhase]),
        gpu: &[CpuPhase],
    ) {
        while self
            .0
            .front()
            .is_some_and(|(from, _)| now.duration_since(*from) > WINDOW)
        {
            self.0.pop_front();
        }
        if self
            .0
            .back()
            .is_none_or(|(from, _)| now.duration_since(*from) >= SECOND)
        {
            self.0.push_back((now, Sums::default()));
        }
        let Some((_, sums)) = self.0.back_mut() else {
            return;
        };
        let waits = phases
            .gate
            .saturating_add(phases.acquire)
            .saturating_add(phases.submit_and_wait);
        sums.frames = sums.frames.saturating_add(1);
        sums.waits = sums.waits.saturating_add(waits);
        sums.cpu = sums.cpu.saturating_add(whole.saturating_sub(waits));
        sums.passes.add(host.iter().chain(record));
        sums.parts.add(parts.iter());
        if !gpu.is_empty() {
            let busy = || gpu.iter().filter(|(name, _)| *name != IDLE_LABEL);
            sums.timed = sums.timed.saturating_add(1);
            sums.gpu = sums.gpu.saturating_add(busy().map(|&(_, took)| took).sum());
            sums.gpu_passes.add(busy());
        }
    }

    /// The report's lines, the processor's, the card's and the stages with
    /// parts; none before a frame.
    pub(super) fn lines(&self) -> Vec<String> {
        let mut all = Sums::default();
        for (_, sums) in &self.0 {
            all.frames = all.frames.saturating_add(sums.frames);
            all.cpu = all.cpu.saturating_add(sums.cpu);
            all.waits = all.waits.saturating_add(sums.waits);
            all.passes.add(sums.passes.0.iter());
            all.parts.add(sums.parts.0.iter());
            all.timed = all.timed.saturating_add(sums.timed);
            all.gpu = all.gpu.saturating_add(sums.gpu);
            all.gpu_passes.add(sums.gpu_passes.0.iter());
        }
        if all.frames == 0 {
            return Vec::new();
        }
        let parts = part_lines(&all.passes.0, all.parts.0, all.frames);
        let cpu = format!(
            "cpu part {:.1} ms of a frame, and {:.1} ms waiting for the card and the screen \
             (mean of {} frames){}",
            mean(all.cpu, all.frames),
            mean(all.waits, all.frames),
            all.frames,
            all.passes.longest(all.frames)
        );
        let gpu = if all.timed == 0 {
            "gpu part not timed".to_owned()
        } else {
            format!(
                "gpu part {:.1} ms of a frame (mean of the {} timed){}",
                mean(all.gpu, all.timed),
                all.timed,
                all.gpu_passes.longest(all.timed)
            )
        };
        [cpu, gpu].into_iter().chain(parts).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// The waits are not the processor's work, the card's idle time is not
    /// the card's, the three longest passes are named by their mean, and a
    /// frame the card did not time does not thin its mean.
    ///
    /// Fails when the idle phase is counted or the card's mean is taken over
    /// all frames.
    #[test]
    fn a_frame_is_split_between_the_processor_and_the_card() {
        let mut shares = Shares::default();
        assert_eq!(shares.lines(), Vec::<String>::new());
        let phases = FramePhases {
            gate: ms(100),
            acquire: ms(20),
            submit_and_wait: ms(30),
            ..FramePhases::default()
        };
        let host = [("events", ms(1)), ("agents", ms(20))];
        let record = [("shadow", ms(4)), ("world", ms(10))];
        let gpu = [(IDLE_LABEL, ms(500)), ("shadow", ms(40)), ("world", ms(90))];
        let now = Instant::now();
        let whole = ms(200);
        shares.frame((now, whole), phases, (&host, &[], &record), &[]);
        let untimed = shares.lines();
        assert_eq!(
            untimed.last().map(String::as_str),
            Some("gpu part not timed")
        );
        // Another second, with one pass less before the others.
        let later = now + SECOND;
        shares.frame((later, whole), phases, (&host[1..], &[], &record), &gpu);
        assert_eq!(
            shares.lines(),
            [
                "cpu part 50.0 ms of a frame, and 150.0 ms waiting for the card and the screen \
                 (mean of 2 frames), longest \"agents\" 20.0 ms, \"world\" 10.0 ms, \"shadow\" \
                 4.0 ms",
                "gpu part 130.0 ms of a frame (mean of the 1 timed), longest \"world\" 90.0 ms, \
                 \"shadow\" 40.0 ms",
            ]
        );
    }

    /// Every stage with parts is told by its frames' mean, the longest stage
    /// and part first, the smallest parts as one; a part one frame did not
    /// have (a window opened) counts over all of them.
    ///
    /// Fails when a stage is told with every stage's parts.
    #[test]
    fn the_stages_parts_are_told_by_their_mean() {
        let us = Duration::from_micros;
        let mut shares = Shares::default();
        let host = [("load", ms(1)), ("scene", ms(2)), ("ui", ms(6))];
        let parts = [
            (("load", "frame layout"), us(500)),
            (("ui", "Chat"), ms(2)),
            (("ui", "Party"), us(8)),
            (("ui", "frame layout"), us(2)),
        ];
        let opened = [
            parts[0],
            parts[1],
            (("ui", "Performance"), ms(6)),
            parts[2],
            parts[3],
        ];
        let now = Instant::now();
        for (at, parts) in [(now, &parts[..]), (now, &opened), (now + SECOND, &parts)] {
            let phases = FramePhases::default();
            shares.frame((at, ms(9)), phases, (&host, parts, &[]), &[]);
        }
        assert_eq!(
            shares.lines().get(2..),
            Some(
                &[
                    "work     \"ui\" 6.00 ms of a frame: \"Chat\" 2.00, \"Performance\" 2.00, \
                     2 smaller 0.01"
                        .to_owned(),
                    "work     \"load\" 1.00 ms of a frame: \"frame layout\" 0.50".to_owned(),
                ][..]
            )
        );
    }

    /// Seconds older than the window are gone.
    #[test]
    fn old_seconds_are_dropped() {
        let mut shares = Shares::default();
        let now = Instant::now();
        let frame = |shares: &mut Shares, at, whole| {
            shares.frame((at, whole), FramePhases::default(), (&[], &[], &[]), &[]);
        };
        frame(&mut shares, now, ms(900));
        frame(&mut shares, now + WINDOW + SECOND, ms(10));
        let lines = shares.lines();
        assert!(
            lines
                .first()
                .is_some_and(|l| l.starts_with("cpu part 10.0 ms")),
            "{lines:?}"
        );
    }
}
