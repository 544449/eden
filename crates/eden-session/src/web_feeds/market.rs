//! The driver: GWToolbox's GWMarket browser over `eden-web`. A Socket.IO
//! session (`eden_web::socketio`) runs on a feed to `gwmarket.net`, and the
//! purchase report goes up as one `POST`. The rules are
//! `eden_client::web_feeds::market`'s.
//!
//! **Each frame** the owner calls [`MarketDriver::frame`]:
//! - `wanted` is GWToolbox's `ShouldConnect` (1331–1334): the market window
//!   shown and not collapsed, or My Shop shown. Unwanted, the own shop is
//!   closed (`closeShop`) and the socket drops at once.
//! - The owner calls `state.search` / `state.contact` from the window, and
//!   [`MarketDriver::whisper_sent`] when the player sends a whisper.
//!
//! `web_feeds::host` holds it for the live session; the
//! GWMarket window (`world_ui::hud::market_window`) frames it.

use std::time::{Duration, Instant};

use eden_client::web_feeds::market::{Market, MarketPrefs, PURCHASE_URL, SOCKET_URL};
use eden_web::socketio::{Session, SessionEvent, emit};
use eden_web::{FeatureSwitch, FeedEvent, Limits, Message, Policy, WebClient};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use super::{Socket, USER_AGENT};

/// `SetConnectTimeoutSec(3)` (1577).
const PURCHASE_CONNECT: Duration = Duration::from_secs(3);
/// `SetTimeoutSec(5)` (1576).
const PURCHASE_TIMEOUT: Duration = Duration::from_secs(5);
/// How long an unwanted socket stays for its queued `closeShop` (OURS:
/// GWToolbox's `Disconnect` sends it on its socket thread before closing).
const CLOSE_GRACE: Duration = Duration::from_millis(500);
/// The largest reply to the purchase report read (OURS; GWToolbox ignores it).
const PURCHASE_REPLY_MAX: usize = 64 * 1024;

/// The largest Socket.IO message: the listings of every item come in one
/// event, so up to the JSON reader's own bound (`builds::json::MAX_INPUT`).
const MAX_MARKET_MESSAGE: usize = eden_client::qol::builds::json::MAX_INPUT;

/// The Socket.IO feed's client.
fn market_client(handle: Handle) -> WebClient {
    WebClient::new(
        handle,
        Policy::approved(),
        Limits {
            max_message: MAX_MARKET_MESSAGE,
            ..Limits::default()
        },
        USER_AGENT,
    )
}

/// The purchase report's client: GWToolbox's 3 s / 5 s timeouts.
fn purchase_client(handle: Handle) -> WebClient {
    WebClient::new(handle, Policy::approved(), purchase_limits(), USER_AGENT)
}

fn purchase_limits() -> Limits {
    Limits {
        connect: PURCHASE_CONNECT,
        io: PURCHASE_TIMEOUT,
        max_body: PURCHASE_REPLY_MAX,
        max_message: MAX_MARKET_MESSAGE,
    }
}

/// The driver.
pub struct MarketDriver {
    socket: Socket,
    session: Session,
    /// The market's state (the window reads it).
    pub state: Market,
    rest: WebClient,
    /// `send_anonymous_gameplay_info` for the purchase report.
    gameplay: FeatureSwitch,
    report: Option<JoinHandle<Option<()>>>,
    last_frame: Option<Instant>,
    /// Unwanted with `closeShop` queued: the socket kept until then.
    closing: Option<Instant>,
    /// Tests: loopback URLs instead of `gwmarket.net`'s.
    #[cfg(test)]
    pub(super) urls_override: Option<(String, String)>,
}

impl MarketDriver {
    /// A driver on `handle`; it opens nothing until the window wants it.
    pub fn new(handle: Handle) -> Self {
        Self::with_clients(market_client(handle.clone()), purchase_client(handle))
    }

    pub(super) fn with_clients(feed: WebClient, rest: WebClient) -> Self {
        Self {
            socket: Socket::new(feed),
            session: Session::new(),
            state: Market::new(),
            rest,
            gameplay: FeatureSwitch::new(false),
            report: None,
            last_frame: None,
            closing: None,
            #[cfg(test)]
            urls_override: None,
        }
    }

    #[allow(
        clippy::unused_self,
        reason = "the test build reads its override from self"
    )]
    fn socket_url(&self) -> String {
        #[cfg(test)]
        if let Some((socket, _)) = &self.urls_override {
            return socket.clone();
        }
        SOCKET_URL.to_owned()
    }

    #[allow(
        clippy::unused_self,
        reason = "the test build reads its override from self"
    )]
    fn purchase_url(&self) -> String {
        #[cfg(test)]
        if let Some((_, purchase)) = &self.urls_override {
            return purchase.clone();
        }
        PURCHASE_URL.to_owned()
    }

    /// Whether a socket is open or opening.
    pub fn connected(&self) -> bool {
        self.socket.feed.is_some()
    }

    fn reset_session(&mut self) {
        self.session = Session::new();
        self.state.closed();
    }

    /// One frame (`Update`, 1702–1735).
    pub fn frame(&mut self, now: Instant, wanted: bool, prefs: &MarketPrefs) {
        let delta = self
            .last_frame
            .map_or(Duration::ZERO, |t| now.saturating_duration_since(t));
        self.last_frame = Some(now);
        if wanted {
            self.closing = None;
        } else if self.state.is_ready() && self.closing.is_none() {
            // `Disconnect` (912–917): `CloseShop(my_shop)` first; the
            // socket kept until the queued line is out (OURS: a grace).
            self.state.close_own_shop();
            let queued = self.state.has_outgoing();
            self.flush();
            if queued {
                self.closing = now.checked_add(CLOSE_GRACE);
            }
        }
        let closing = self.closing.is_some_and(|until| now < until);
        let url = (wanted || closing).then(|| self.socket_url());
        if self.socket.keep(url.as_deref()) {
            self.reset_session();
        }
        for event in self.socket.drain() {
            match event {
                FeedEvent::Connected | FeedEvent::Disconnected(_) => self.reset_session(),
                FeedEvent::Message(Message::Text(text)) => self.receive(&text),
                FeedEvent::Message(_) => {}
            }
        }
        if !wanted {
            if !closing {
                self.closing = None;
            }
            return;
        }
        self.state.tick(delta, prefs);
        self.flush();
    }

    fn flush(&mut self) {
        for array in self.state.take_outgoing() {
            let _ = self.socket.send(emit(&array));
        }
    }

    fn receive(&mut self, text: &str) {
        let (replies, event) = match self.session.receive(text) {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!(error = %e, "market: a packet outside socket.io; ignored");
                return;
            }
        };
        for reply in replies {
            let _ = self.socket.send(reply);
        }
        match event {
            Some(SessionEvent::Ready) => self.state.ready(),
            Some(SessionEvent::Event(array)) => self.state.on_event(&array),
            Some(SessionEvent::Refused(_) | SessionEvent::Closed) => self.state.closed(),
            Some(SessionEvent::Opened(_)) | None => {}
        }
    }

    /// The player sent a whisper to `recipient`: when it answers a
    /// "Whisper" click, the purchase report goes up (with `gameplay_info`
    /// on, and not while one is still in flight: `IsPending`).
    /// Returns whether a report went up.
    pub fn whisper_sent(&mut self, recipient: &str, now: Instant, gameplay_info: bool) -> bool {
        self.gameplay.set(gameplay_info);
        let Some(body) = self.state.whisper_sent(recipient, now, gameplay_info) else {
            return false;
        };
        if self.report.as_ref().is_some_and(|t| !t.is_finished()) {
            return false;
        }
        let client = self.rest.clone();
        let gate = self.gameplay.gate();
        let url = self.purchase_url();
        self.report = Some(self.rest.spawn(&self.gameplay, async move {
            if let Err(e) = client
                .post(gate, &url, "application/json", body.as_bytes(), &[])
                .await
            {
                tracing::debug!(error = %e, "market: purchase report failed");
            }
        }));
        true
    }
}
