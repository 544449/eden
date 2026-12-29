//! The drivers of GWToolbox's trade feed and
//! its Party Broadcast ([`party`]), Market ([`market`]) and `GWDevHub`
//! voice ([`tts`]), beside
//! the trader quotes' (`trader_quotes`). The state and the rules are
//! `eden_client::web_feeds`' (sans-IO); this module only moves text over
//! `eden-web` feeds (tasks on the composition root's runtime,
//! a switch per feature, heartbeat, GWToolbox's rate limit, bounded
//! backoff).
//!
//! **Each frame** the owner calls [`TradeDriver::frame`] with the feed's
//! prefs, whether a socket is wanted (`TradeFeed::wants_socket`: GWToolbox's
//! `maintain_socket`) and where the player is. Wanted: the feed starts (or
//! keeps running); not wanted: its switch goes off, the task and socket are
//! dropped at once, and the log clears (GWToolbox's deliberate close). The
//! returned outputs are what to print on the trade channel.
//!
//! **Wired** ([`host::WebFeeds`], made live by `ui_flow::live`): the trade
//! feed (`world_ui::hud::trade_feed`, the Trade window and the trade chat
//! printing), the Party Broadcast ([`party`], `EdenPartyBroadcast`) and the
//! Market ([`market`], `world_ui::hud::market_window`). The LFG feed has no
//! driver: it never wants its socket (GWToolbox's `maintain_socket = false`).

use std::time::Duration;

use eden_client::web_feeds::trade::{Place, TradeFeed, TradeOutput, TradePrefs};
use eden_web::feature::{FEED_CONNECTION_COST, FEED_CONNECTION_MAX};
use eden_web::feed::{self, Feed, FeedConfig, FeedEvent};
use eden_web::{Backoff, FeatureSwitch, Limits, Message, Policy, WebClient};
use tokio::runtime::Handle;

/// A ping after this much silence (**OURS**: GWToolbox's `easywsclient`
/// sends none; a dead connection otherwise lasts until the OS notices).
const HEARTBEAT: Duration = Duration::from_secs(30);
/// The first reconnect delay (OURS; GWToolbox reconnects on its next
/// `Update` after the rate limiter allows it).
const BACKOFF_BASE: Duration = Duration::from_secs(5);
/// The longest reconnect delay (OURS).
const BACKOFF_MAX: Duration = Duration::from_secs(120);
/// The largest feed message accepted (OURS: a search answer of 100
/// results is a few KiB).
const MAX_MESSAGE: usize = 256 * 1024;
/// Sent as `User-Agent`.
const USER_AGENT: &str = concat!("Eden/", env!("CARGO_PKG_VERSION"));

/// The feeds' client on `handle`.
fn client(handle: Handle) -> WebClient {
    WebClient::new(
        handle,
        Policy::approved(),
        Limits {
            max_message: MAX_MESSAGE,
            ..Limits::default()
        },
        USER_AGENT,
    )
}

/// One feature's socket: its switch and its running feed (with the URL it
/// runs on).
struct Socket {
    client: WebClient,
    switch: FeatureSwitch,
    feed: Option<(String, Feed)>,
}

impl Socket {
    fn new(client: WebClient) -> Self {
        Self {
            client,
            switch: FeatureSwitch::new(false),
            feed: None,
        }
    }

    /// Keeps a feed on `url` running (`Some`) or stops it (`None`). `true`
    /// when a running feed was stopped.
    fn keep(&mut self, url: Option<&str>) -> bool {
        self.keep_with(url, Vec::new())
    }

    /// [`Self::keep`] with extra upgrade headers for a new connection.
    fn keep_with(&mut self, url: Option<&str>, headers: Vec<(String, String)>) -> bool {
        match (url, &self.feed) {
            (Some(url), Some((running, _))) if running == url => false,
            (Some(url), _) => {
                let stopped = self.stop();
                self.switch.set(true);
                let config = FeedConfig {
                    url: url.to_owned(),
                    headers,
                    heartbeat: HEARTBEAT,
                    backoff: Backoff::new(BACKOFF_BASE, BACKOFF_MAX),
                    connection_cost: (FEED_CONNECTION_COST, FEED_CONNECTION_MAX),
                };
                self.feed = Some((
                    url.to_owned(),
                    feed::start(&self.client, &self.switch, config),
                ));
                stopped
            }
            (None, _) => self.stop(),
        }
    }

    /// Switches the feature off: the task and its socket drop at once.
    fn stop(&mut self) -> bool {
        self.switch.set(false);
        self.feed.take().is_some()
    }

    /// The events so far, without waiting.
    fn drain(&mut self) -> Vec<FeedEvent> {
        let mut events = Vec::new();
        if let Some((_, feed)) = self.feed.as_mut() {
            while let Ok(event) = feed.events.try_recv() {
                events.push(event);
            }
        }
        events
    }

    /// Queues `text` on the running feed; `false` without one or once its
    /// task has ended.
    fn send(&self, text: String) -> bool {
        self.feed.as_ref().is_some_and(|(_, feed)| feed.send(text))
    }
}

/// The driver.
pub struct TradeDriver {
    socket: Socket,
    /// The feed's state (the window reads `messages`).
    pub state: TradeFeed,
    /// Tests: a loopback URL instead of the prefs'.
    #[cfg(test)]
    url_override: Option<String>,
}

impl TradeDriver {
    /// A driver on `handle`; opens nothing until a frame wants the socket.
    pub fn new(handle: Handle) -> Self {
        Self::with_client(client(handle))
    }

    fn with_client(client: WebClient) -> Self {
        Self {
            socket: Socket::new(client),
            state: TradeFeed::new(),
            #[cfg(test)]
            url_override: None,
        }
    }

    #[allow(
        clippy::unused_self,
        reason = "the test build reads its override from self"
    )]
    fn url(&self, prefs: TradePrefs) -> String {
        #[cfg(test)]
        if let Some(url) = &self.url_override {
            return url.clone();
        }
        prefs.url().to_owned()
    }

    /// One frame: keep or drop the socket, apply what arrived, send what is
    /// queued; the lines to print.
    pub fn frame(&mut self, prefs: TradePrefs, wanted: bool, place: Place) -> Vec<TradeOutput> {
        let url = wanted.then(|| self.url(prefs));
        if self.socket.keep(url.as_deref()) && !wanted {
            self.state.closed();
        }
        let mut out = Vec::new();
        for event in self.socket.drain() {
            match event {
                FeedEvent::Connected => self.state.connected(),
                FeedEvent::Message(Message::Text(text)) => {
                    out.extend(self.state.receive(&text, &prefs, place));
                }
                FeedEvent::Message(_) | FeedEvent::Disconnected(_) => {}
            }
        }
        while let Some(text) = self.state.outgoing() {
            let _ = self.socket.send(text);
        }
        out
    }
}

// The live session's trade feed driver.
pub mod host;
// The Completion window's hero portraits.
pub mod hero_portraits;
pub mod hom;
pub mod livesplit;
pub mod market;
pub mod party;
pub mod server_location;
// The Target Info window's wiki fetch.
pub mod target_info;
pub mod teamspeak;
pub mod teamspeak5;
pub mod tts;
pub mod twitch;

#[cfg(any(test, feature = "test-support"))]
pub mod loopback;
#[cfg(test)]
mod tests;
