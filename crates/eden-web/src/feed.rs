//! A long-lived websocket feed (trade, LFG, Party Broadcast):
//! connect under the feature's switch and GWToolbox's connection
//! [`RateLimiter`], keep it alive with a heartbeat, hand messages out, send
//! what the feature queues, reconnect after a bounded [`Backoff`]. Turning
//! the switch off drops the task and its socket at once.

use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::client::{WebClient, WebSocket};
use crate::error::{Error, Result};
use crate::feature::{Backoff, FeatureSwitch, RateLimiter};
use crate::ws::Message;

/// A feed's settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedConfig {
    /// The `wss://` URL.
    pub url: String,
    /// Extra upgrade headers.
    pub headers: Vec<(String, String)>,
    /// A ping after this long without a message; a second silent period
    /// drops the connection.
    pub heartbeat: Duration,
    /// Reconnect delays.
    pub backoff: Backoff,
    /// GWToolbox's per-connection cost and debt bound.
    pub connection_cost: (Duration, Duration),
}

/// What a feed reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedEvent {
    /// Connected (the upgrade succeeded).
    Connected,
    /// A message.
    Message(Message),
    /// The connection ended or failed; a reconnect follows after the backoff.
    Disconnected(Error),
}

/// A running feed: its events, its outgoing queue, its task.
#[derive(Debug)]
pub struct Feed {
    /// The events, in order.
    pub events: mpsc::UnboundedReceiver<FeedEvent>,
    outgoing: mpsc::UnboundedSender<String>,
    task: JoinHandle<Option<()>>,
}

impl Feed {
    /// Queues a text message for the connection (sent once connected).
    /// `false` when the feed has ended.
    pub fn send(&self, text: String) -> bool {
        self.outgoing.send(text).is_ok()
    }

    /// Whether the task has ended (the switch went off, or the events were
    /// dropped).
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.task.is_finished()
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Starts `config`'s feed on `client`'s runtime under `switch`.
#[must_use]
pub fn start(client: &WebClient, switch: &FeatureSwitch, config: FeedConfig) -> Feed {
    let (events_tx, events) = mpsc::unbounded_channel();
    let (outgoing, outgoing_rx) = mpsc::unbounded_channel();
    let task = client.spawn(
        switch,
        run(
            client.clone(),
            switch.clone(),
            config,
            events_tx,
            outgoing_rx,
        ),
    );
    Feed {
        events,
        outgoing,
        task,
    }
}

/// The reconnect loop.
async fn run(
    client: WebClient,
    switch: FeatureSwitch,
    mut config: FeedConfig,
    events: mpsc::UnboundedSender<FeedEvent>,
    mut outgoing: mpsc::UnboundedReceiver<String>,
) {
    let (cost, max) = config.connection_cost;
    let mut limiter = RateLimiter::new(Instant::now(), cost, max);
    let headers: Vec<(&str, &str)> = config
        .headers
        .iter()
        .map(|(n, v)| (n.as_str(), v.as_str()))
        .collect();
    loop {
        let now = Instant::now();
        if !limiter.try_take(now) {
            tokio::time::sleep(limiter.wait(now)).await;
            continue;
        }
        let ended = match client.websocket(switch.gate(), &config.url, &headers).await {
            Ok(mut ws) => {
                config.backoff.reset();
                if events.send(FeedEvent::Connected).is_err() {
                    return;
                }
                session(&mut ws, config.heartbeat, &events, &mut outgoing).await
            }
            Err(error) => error,
        };
        if events.send(FeedEvent::Disconnected(ended)).is_err() {
            return;
        }
        tokio::time::sleep(config.backoff.delay()).await;
    }
}

/// One connection: messages out, queued sends in, a heartbeat; returns
/// why it ended.
async fn session(
    ws: &mut WebSocket,
    heartbeat: Duration,
    events: &mpsc::UnboundedSender<FeedEvent>,
    outgoing: &mut mpsc::UnboundedReceiver<String>,
) -> Error {
    let mut pinged = false;
    loop {
        let step: Result<Option<Message>> = tokio::select! {
            received = tokio::time::timeout(heartbeat, ws.recv()) => match received {
                Ok(Ok(message)) => Ok(Some(message)),
                Ok(Err(error)) => Err(error),
                Err(_) if pinged => Err(Error::Timeout),
                Err(_) => {
                    pinged = true;
                    ws.ping().await.map(|()| None)
                }
            },
            Some(text) = outgoing.recv() => ws.send_text(&text).await.map(|()| None),
        };
        match step {
            Ok(Some(Message::Pong)) => pinged = false,
            Ok(Some(message)) => {
                pinged = false;
                let closed = matches!(message, Message::Close(_));
                if events.send(FeedEvent::Message(message)).is_err() {
                    return Error::Closed;
                }
                if closed {
                    return Error::Closed;
                }
            }
            Ok(None) => {}
            Err(error) => return error,
        }
    }
}
