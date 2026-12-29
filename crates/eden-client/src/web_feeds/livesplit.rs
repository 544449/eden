//! GWToolbox's `LiveSplit` websocket server (`Windows/ObjectiveTimerWindow.cpp`,
//! `upstream/dev` `e49e6ad6f`, 177–248, 1073–1095). The objective timer's
//! run events go to a local websocket that `LiveSplit` (One, or the
//! `LiveSplit` Server component) subscribes to. Sans-IO: the prefs and the
//! messages. The composition root runs the server (`eden_web::local_ws`,
//! 127.0.0.1 only).
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`LiveSplitPrefs`] | `websocket_mode = None` (185: off), `websocket_server_port = 9001` (`.h` 48) |
//! | [`LiveSplitFormat`] | `WebsocketMode::LiveSplitOneJSON` (the mode turned on by the checkbox, 1075), `LiveSplitServerCommand` |
//! | [`TimerEvent::message`] | `WebsocketSendMessage` (239–248): `{"command": "<event>"}`, or the bare event |
//! | [`TimerEvent`] | `reset` + `start` when a run starts (588–589), `reset` when it stops (1248), `split` per objective done (1536, 1564) |
//!
//! **Default off** (GWToolbox's): no port is opened until the player turns the
//! server on.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT).

/// `websocket_server_port`'s default.
pub const DEFAULT_PORT: u16 = 9001;

/// The message format.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LiveSplitFormat {
    /// `LiveSplit` One's JSON: `{"command": "split"}`.
    #[default]
    OneJson,
    /// `LiveSplit` Server's bare commands: `split`.
    ServerCommand,
}

/// The server's prefs, GWToolbox's defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveSplitPrefs {
    /// Run the server (off).
    pub enabled: bool,
    /// The port on 127.0.0.1 (9001; 0 is not a port to serve on).
    pub port: u16,
    /// The format (`LiveSplit` One JSON).
    pub format: LiveSplitFormat,
}

impl Default for LiveSplitPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_PORT,
            format: LiveSplitFormat::OneJson,
        }
    }
}

impl LiveSplitPrefs {
    /// The port to serve on, when the server should run.
    #[must_use]
    pub const fn serve_on(&self) -> Option<u16> {
        if self.enabled && self.port != 0 {
            Some(self.port)
        } else {
            None
        }
    }
}

/// A run event the timer publishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerEvent {
    /// `reset`.
    Reset,
    /// `start`.
    Start,
    /// `split`.
    Split,
}

impl TimerEvent {
    /// The event's word.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Reset => "reset",
            Self::Start => "start",
            Self::Split => "split",
        }
    }

    /// The text sent in `format` (GWToolbox writes a space after the colon).
    #[must_use]
    pub fn message(self, format: LiveSplitFormat) -> String {
        match format {
            LiveSplitFormat::OneJson => format!("{{\"command\": \"{}\"}}", self.word()),
            LiveSplitFormat::ServerCommand => self.word().to_owned(),
        }
    }

    /// A run started: `reset`, then `start` (588–589).
    pub const RUN_STARTED: [Self; 2] = [Self::Reset, Self::Start];
}

/// The objective timer's newest run as the watch reads it each frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunView {
    /// Which run it is (its start); a new value is a new run.
    pub run_start: std::time::Instant,
    /// Still running.
    pub active: bool,
    /// Stopped by a defeat or a stop (`StopObjectives`).
    pub failed: bool,
    /// Objectives done so far.
    pub done: usize,
}

impl RunView {
    /// The objective timer's set as the watch reads it: its start, whether
    /// it still times, whether it failed, and how many objectives completed
    /// (GWToolbox splits on each completion, 1536 / 1564).
    #[must_use]
    pub fn of(set: &crate::timers::objectives::ObjectiveSet) -> Self {
        Self {
            run_start: set.run_start,
            active: set.active,
            failed: set.failed,
            done: set
                .objectives
                .iter()
                .filter(|o| o.status == crate::timers::objectives::Status::Completed)
                .count(),
        }
    }
}

/// Turns the objective timer's frames into GWToolbox's run events: a new run
/// is `reset` + `start` (`AddObjectiveSet`, 588–589), each objective done a
/// `split` (1536, 1564), a run stopped by a defeat or a stop a `reset`
/// (`StopObjectives`, 1248).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunWatch {
    last: Option<RunView>,
}

impl RunWatch {
    /// The events since the last frame's view.
    pub fn observe(&mut self, now: Option<RunView>) -> Vec<TimerEvent> {
        let mut out = Vec::new();
        match (self.last, now) {
            (_, None) => {}
            (Some(last), Some(run)) if last.run_start == run.run_start => {
                out.extend(std::iter::repeat_n(
                    TimerEvent::Split,
                    run.done.saturating_sub(last.done),
                ));
                if last.active && !run.active && run.failed {
                    out.push(TimerEvent::Reset);
                }
            }
            (_, Some(run)) => {
                out.extend(TimerEvent::RUN_STARTED);
                out.extend(std::iter::repeat_n(TimerEvent::Split, run.done));
            }
        }
        if now.is_some() {
            self.last = now;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new run starts `LiveSplit`, each objective done splits, a failed run
    /// resets; a run that completes sends no reset.
    ///
    /// Fails when any stop resets.
    #[test]
    fn the_run_watch_speaks_gwtoolbox_s_events() {
        use TimerEvent::{Reset, Split, Start};
        let t0 = std::time::Instant::now();
        let run = |done, active, failed| RunView {
            run_start: t0,
            active,
            failed,
            done,
        };
        let mut w = RunWatch::default();
        assert_eq!(w.observe(None), []);
        assert_eq!(w.observe(Some(run(0, true, false))), [Reset, Start]);
        assert_eq!(w.observe(Some(run(0, true, false))), []);
        assert_eq!(w.observe(Some(run(2, true, false))), [Split, Split]);
        assert_eq!(
            w.observe(Some(run(3, false, false))),
            [Split],
            "completed: no reset"
        );
        let mut w = RunWatch::default();
        let _ = w.observe(Some(run(1, true, false)));
        assert_eq!(w.observe(Some(run(1, false, true))), [Reset], "defeat");
        let later = RunView {
            run_start: t0 + std::time::Duration::from_secs(1),
            ..run(0, true, false)
        };
        assert_eq!(w.observe(Some(later)), [Reset, Start], "a new run");
    }

    /// The objective timer's set as the watch reads it —
    /// the completed objectives count, the others do not.
    ///
    /// Fails when every objective is counted.
    #[test]
    fn a_run_counts_its_completed_objectives() {
        use crate::timers::objectives::{Name, Objective, ObjectiveSet, Status};
        let t0 = std::time::Instant::now();
        let mut set = ObjectiveSet::new(7, t0);
        for status in [
            Status::Completed,
            Status::Started,
            Status::Completed,
            Status::NotStarted,
        ] {
            let mut o = Objective::new(Name::Label("x"));
            o.status = status;
            set.objectives.push(o);
        }
        let v = RunView::of(&set);
        assert_eq!(
            (v.run_start, v.active, v.failed, v.done),
            (t0, true, false, 2)
        );
    }

    /// The defaults are off on 9001; the two formats' text.
    ///
    /// Fails when `enabled` is on by default.
    #[test]
    fn livesplit_is_off_by_default_and_speaks_both_formats() {
        let prefs = LiveSplitPrefs::default();
        assert_eq!(prefs.serve_on(), None, "off by default");
        assert_eq!(prefs.port, 9001);
        let on = LiveSplitPrefs {
            enabled: true,
            ..prefs
        };
        assert_eq!(on.serve_on(), Some(9001));
        assert_eq!(LiveSplitPrefs { port: 0, ..on }.serve_on(), None);
        assert_eq!(
            TimerEvent::Split.message(LiveSplitFormat::OneJson),
            r#"{"command": "split"}"#
        );
        assert_eq!(
            TimerEvent::Start.message(LiveSplitFormat::ServerCommand),
            "start"
        );
        assert_eq!(
            TimerEvent::RUN_STARTED.map(TimerEvent::word),
            ["reset", "start"]
        );
    }
}
