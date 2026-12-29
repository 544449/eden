//! The driver: the `LiveSplit` websocket server on 127.0.0.1
//! (`eden_web::local_ws::LocalHub`), run while its prefs say so. The rules
//! are `eden_client::web_feeds::livesplit`'s.
//!
//! **Each frame** the owner calls [`LiveSplitDriver::frame`] with the prefs:
//! - on: the server is bound on the port, rebound when the port changes;
//! - off: the switch closes the listener and every client at once.
//!
//! A port that cannot be bound is not retried until the prefs change
//! (GWToolbox logs and stays stopped; its "Restart" button is
//! `LiveSplitDriver::restart`). The objective timer calls
//! [`LiveSplitDriver::send`] with its run events.
//!
//! Held by `web_feeds::host` (installed on the live runtime)
//! and pumped each frame by `world_ui::hud::trade_feed`'s `livesplit_frame`.

use eden_client::web_feeds::livesplit::{LiveSplitPrefs, TimerEvent};
use eden_web::FeatureSwitch;
use eden_web::local_ws::LocalHub;
use tokio::runtime::Handle;

/// The server's state, for the prefs' status line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Not running.
    Stopped,
    /// Serving on 127.0.0.1 at this port.
    Running(u16),
    /// This port could not be bound.
    Failed(u16),
}

/// The driver.
pub struct LiveSplitDriver {
    handle: Handle,
    switch: FeatureSwitch,
    hub: Option<LocalHub>,
    status: Status,
}

impl LiveSplitDriver {
    /// A stopped driver on `handle`.
    pub fn new(handle: Handle) -> Self {
        Self {
            handle,
            switch: FeatureSwitch::new(false),
            hub: None,
            status: Status::Stopped,
        }
    }

    /// The server's state.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn status(&self) -> Status {
        self.status
    }

    fn stop(&mut self) {
        self.switch.set(false);
        self.hub = None;
        self.status = Status::Stopped;
    }

    /// One frame: serve on the prefs' port, or stop.
    pub fn frame(&mut self, prefs: LiveSplitPrefs) {
        let Some(port) = prefs.serve_on() else {
            if self.status != Status::Stopped {
                self.stop();
            }
            return;
        };
        match self.status {
            Status::Running(p) | Status::Failed(p) if p == port => return,
            _ => {}
        }
        self.stop();
        self.switch = FeatureSwitch::new(true);
        match LocalHub::start(&self.handle, &self.switch, port) {
            Ok(hub) => {
                self.hub = Some(hub);
                self.status = Status::Running(port);
            }
            Err(error) => {
                tracing::debug!(%error, port, "livesplit: the server did not start");
                self.switch.set(false);
                self.status = Status::Failed(port);
            }
        }
    }

    /// Publishes `event` to the connected programs; how many there are.
    pub fn send(&self, event: TimerEvent, prefs: LiveSplitPrefs) -> usize {
        self.hub
            .as_ref()
            .map_or(0, |hub| hub.publish(&event.message(prefs.format)))
    }
}
