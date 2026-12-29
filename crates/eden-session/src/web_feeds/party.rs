//! The driver: GWToolbox's Party Broadcast over an `eden-web` feed. The
//! rules are `eden_client::web_feeds::party_broadcast`'s; this only keeps
//! the socket and moves the text.
//!
//! **Each frame** the owner calls [`PartyBroadcastDriver::frame`]. `active`
//! is `send_anonymous_gameplay_info && in an outpost` (`Update`, 335);
//! inactive, the socket drops at once. The snapshot is the outpost's
//! listings, or `None` while the map loads. The owner also calls
//! [`PartyBroadcastDriver::changed`] on GWToolbox's UI messages (map loaded,
//! a party-search entry created / updated / removed / renumbered, a
//! player's party size).
//!
//! The socket opens on the first send, as GWToolbox's `ThreadedWebSocket`
//! connects on `Send`, and closes when there is nothing to broadcast.
//! A drop makes the next send the whole list.
//!
//! **Identity**:
//! - `X-Api-Key` is GWToolbox's form, `gwtoolbox-<version>-<size>`, filled
//!   with Eden's version and the running executable's size ([`api_key`]).
//! - `X-Account-Uuid` is never sent.
//! - `User-Agent` is the client's own.
//!
//! `web_feeds::host` holds it for the live session; the
//! world UI (`world_ui::hud::trade_feed`) pumps it each frame, its switch
//! `EdenPartyBroadcast` (on by default, as in GWToolbox).

use std::sync::OnceLock;
use std::time::Instant;

use eden_client::web_feeds::party_broadcast::{
    self, Action, Broadcaster, PARTY_URL, Snapshot, headers,
};
use eden_web::{FeedEvent, WebClient};
use tokio::runtime::Handle;

use super::{Socket, client};

/// `X-Api-Key`: `gwtoolbox-<Eden's version>-<the executable's size, rounded
/// up to 16>`, as GWToolbox builds it from its DLL. Without a readable
/// executable the size is 0. GWToolbox would send an empty key there.
pub fn api_key() -> &'static str {
    static KEY: OnceLock<String> = OnceLock::new();
    KEY.get_or_init(|| {
        let size = std::env::current_exe()
            .and_then(std::fs::metadata)
            .map_or(0, |m| m.len());
        party_broadcast::api_key(env!("CARGO_PKG_VERSION"), size)
    })
}

/// The driver.
pub struct PartyBroadcastDriver {
    socket: Socket,
    state: Broadcaster,
    /// Tests: a loopback URL instead of [`PARTY_URL`].
    #[cfg(test)]
    pub(super) url_override: Option<String>,
}

impl PartyBroadcastDriver {
    /// A driver on `handle`. It opens nothing until it has a list to send.
    pub fn new(handle: Handle, now: Instant) -> Self {
        Self::with_client(client(handle), now)
    }

    pub(super) fn with_client(client: WebClient, now: Instant) -> Self {
        Self {
            socket: Socket::new(client),
            state: Broadcaster::new(now),
            #[cfg(test)]
            url_override: None,
        }
    }

    #[allow(
        clippy::unused_self,
        reason = "the test build reads its override from self"
    )]
    fn url(&self) -> String {
        #[cfg(test)]
        if let Some(url) = &self.url_override {
            return url.clone();
        }
        PARTY_URL.to_owned()
    }

    /// A watched UI message arrived.
    pub fn changed(&mut self, now: Instant) {
        self.state.changed(now);
    }

    /// Whether a socket is open or opening.
    pub fn connected(&self) -> bool {
        self.socket.feed.is_some()
    }

    /// One frame (`Update`, 325–343).
    pub fn frame(&mut self, now: Instant, active: bool, snapshot: Option<&Snapshot>) {
        for event in self.socket.drain() {
            if let FeedEvent::Disconnected(_) = event {
                self.state.closed(now);
            }
        }
        if !active {
            if self.socket.stop() {
                self.state.closed(now);
            }
            return;
        }
        match self.state.poll(now, snapshot) {
            Action::Idle => {}
            Action::Send(text) => {
                let url = self.url();
                let headers = headers(api_key());
                self.socket.keep_with(Some(&url), headers);
                if !self.socket.send(text) {
                    self.state.closed(now);
                }
            }
            Action::Disconnect => {
                if self.socket.stop() {
                    self.state.closed(now);
                }
            }
        }
    }
}
