//! A map load's wall clock, phase by phase: one report line per half of the
//! load -- the decode on the worker,
//! the upload on the render thread -- so a slow phase names itself.
//!
//! Eden-original; no reference-project provenance.

use std::time::{Duration, Instant};

/// The laps of one load half, in order.
pub struct LoadClock {
    last: Instant,
    laps: Vec<(&'static str, Duration)>,
}

impl LoadClock {
    /// Starts the clock now.
    pub fn start() -> Self {
        Self {
            last: Instant::now(),
            laps: Vec::new(),
        }
    }

    /// Charges the time since the previous lap (or the start) to `phase`.
    pub fn lap(&mut self, phase: &'static str) {
        let now = Instant::now();
        self.laps.push((phase, now.duration_since(self.last)));
        self.last = now;
    }

    /// `"<what>: <total> ms = a 12 ms, b 345 ms, ..."`, slowest phase first.
    pub fn line(&self, what: &str) -> String {
        let total: Duration = self.laps.iter().map(|(_, took)| *took).sum();
        let mut laps = self.laps.clone();
        laps.sort_by_key(|lap| std::cmp::Reverse(lap.1));
        let phases: Vec<String> = laps
            .iter()
            .map(|(phase, took)| format!("{phase} {} ms", took.as_millis()))
            .collect();
        format!("{what}: {} ms = {}", total.as_millis(), phases.join(", "))
    }
}

/// The load's pipeline prepare, from its start and the device's
/// [`PipelineStats`](eden_render::PipelineStats) on either side: keys asked,
/// built and the build time.
pub fn report_pipelines(
    file_id: u32,
    keys: usize,
    began: Instant,
    before: eden_render::PipelineStats,
    after: eden_render::PipelineStats,
) {
    crate::report(&format_args!(
        "map {file_id} load (pipelines): {} ms, {keys} keys, {} built ({:.0} ms building), {} reused",
        began.elapsed().as_millis(),
        after.at_load.saturating_sub(before.at_load),
        after.build_ms - before.build_ms,
        after.reused.saturating_sub(before.reused),
    ));
}

/// `"<what> in N ms"`, timed from `began`.
pub fn report_since(what: &str, began: Instant) {
    crate::report(&format_args!(
        "{what} in {} ms",
        began.elapsed().as_millis()
    ));
}

/// The headless shot's pipeline prepare, as the window's load does it
/// (`map_view::load`), timed and reported.
///
/// # Errors
///
/// As [`eden_render::offscreen_map::OffscreenMap::prepare_pipelines`]: the
/// scene's, the OIT pair's and the shadow casters'.
pub fn prepare_scene(
    file_id: u32,
    shot: &mut eden_render::offscreen_map::OffscreenMap,
) -> Result<(), eden_render::RenderError> {
    let (began, before) = (Instant::now(), shot.scene().pipeline_stats());
    let keys = shot.prepare_pipelines()?;
    report_pipelines(file_id, keys, began, before, shot.scene().pipeline_stats());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::LoadClock;
    use std::time::Duration;

    /// The line totals the laps and lists the slowest first.
    #[test]
    fn the_line_lists_the_slowest_phase_first() {
        let mut clock = LoadClock::start();
        clock.laps = vec![
            ("a", Duration::from_millis(5)),
            ("b", Duration::from_millis(30)),
        ];
        assert_eq!(clock.line("load"), "load: 35 ms = b 30 ms, a 5 ms");
        clock.lap("c");
        assert_eq!(clock.laps.last().map(|lap| lap.0), Some("c"));
    }
}
