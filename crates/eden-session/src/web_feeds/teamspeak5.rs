//! The driver of GWToolbox's Teamspeak 5 module: the "Remote Apps"
//! websocket (`eden_web::WebClient::local_websocket`, 127.0.0.1 only) and
//! the invite POST. The rules are `eden_client::web_feeds::teamspeak5`'s.
//!
//! - [`Ts5Driver::connect`]: `Connect` (`Teamspeak5Module.cpp` 270-311):
//!   the socket, "Teamspeak 5 connected" or the failure line when the
//!   player asked, then the handshake with the saved API key.
//! - Each message is handed back ([`Ts5Event::Message`]); the world applies
//!   it (`OnWebsocketMessage`).
//! - [`Ts5Driver::disconnect`] / off: the socket closed (`pending_disconnect`).
//! - [`Ts5Driver::invite`]: `/ts5`'s invite POST.
//!
//! Held by `web_feeds::host`; pumped by `world_ui::teamspeak`.

use std::sync::mpsc;

use eden_client::eden_text::EdenText;
use eden_client::web_feeds::teamspeak::Server;
use eden_client::web_feeds::teamspeak5::handshake;
use eden_web::{FeatureSwitch, Message, WebClient};
use tokio::runtime::Handle;

use super::teamspeak::{TsEvent, TsStatus, invite, invite_client};

/// What the socket reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ts5Event {
    /// A local chat line, the invite's line or failure.
    Ts(TsEvent),
    /// The socket opened.
    Open,
    /// A message from Teamspeak 5.
    Message(String),
    /// The socket closed (`WebSocket::CLOSED`).
    Closed,
}

/// The driver.
pub struct Ts5Driver {
    /// The invite POST's client (the socket uses it too: no host).
    client: WebClient,
    /// The module's switch (the invite's gate).
    on: FeatureSwitch,
    /// This connection's switch: off closes the socket.
    socket: FeatureSwitch,
    port: u16,
    status: TsStatus,
    tx: mpsc::Sender<Ts5Event>,
    rx: mpsc::Receiver<Ts5Event>,
}

impl Ts5Driver {
    /// An off driver on `handle`.
    pub fn new(handle: Handle) -> Self {
        Self::with_client(invite_client(handle))
    }

    pub(super) fn with_client(client: WebClient) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            client,
            on: FeatureSwitch::new(false),
            socket: FeatureSwitch::new(false),
            port: 5899,
            status: TsStatus::Disconnected,
            tx,
            rx,
        }
    }

    /// "Enable Teamspeak 5 integration": off closes the socket.
    pub fn set_enabled(&mut self, on: bool) {
        if self.on.is_on() == on {
            return;
        }
        self.on.set(on);
        if !on {
            self.disconnect();
        }
    }

    /// `ws_port`: the tests point it at their loopback server.
    #[cfg(test)]
    pub fn set_port(&mut self, port: u16) {
        self.port = port;
    }

    pub const fn status(&self) -> TsStatus {
        self.status
    }

    /// `Connect(user_invoked)` with the saved `api_key`; nothing while
    /// connecting or connected, or while off.
    pub fn connect(&mut self, user: bool, api_key: &str) {
        if self.status != TsStatus::Disconnected || !self.on.is_on() {
            return;
        }
        self.status = TsStatus::Connecting;
        self.socket.set(false);
        self.socket = FeatureSwitch::new(true);
        let gate = self.on.gate();
        let (client, port, tx) = (self.client.clone(), self.port, self.tx.clone());
        let hello = handshake(api_key);
        let task = async move {
            let Ok(mut ws) = client.local_websocket(gate, port).await else {
                if user {
                    let _ = tx.send(Ts5Event::Ts(TsEvent::Line(EdenText::Ts5ConnectFailed)));
                }
                let _ = tx.send(Ts5Event::Closed);
                return;
            };
            if user {
                let _ = tx.send(Ts5Event::Ts(TsEvent::Line(EdenText::Ts5Connected)));
            }
            let _ = tx.send(Ts5Event::Open);
            if ws.send_text(&hello).await.is_ok() {
                loop {
                    match ws.recv().await {
                        Ok(Message::Text(text)) => {
                            if tx.send(Ts5Event::Message(text)).is_err() {
                                break;
                            }
                        }
                        Ok(Message::Binary(_) | Message::Pong) => {}
                        Ok(Message::Close(_)) | Err(_) => break,
                    }
                }
            }
            let _ = tx.send(Ts5Event::Closed);
        };
        drop(self.client.spawn(&self.socket, task));
    }

    /// The status button's "Click to disconnect", or off.
    pub fn disconnect(&mut self) {
        self.socket.set(false);
        self.status = TsStatus::Disconnected;
        // The closed socket's late events are dropped.
        let (tx, rx) = mpsc::channel();
        (self.tx, self.rx) = (tx, rx);
    }

    /// `/ts5`'s invite for `server`.
    pub fn invite(&self, server: Server) {
        let (client, gate, tx) = (self.client.clone(), self.on.gate(), self.tx.clone());
        drop(self.client.spawn(&self.on, async move {
            let _ = tx.send(Ts5Event::Ts(invite(&client, gate, &server).await));
        }));
    }

    /// One frame: the events since the last.
    pub fn frame(&mut self) -> Vec<Ts5Event> {
        let mut out = Vec::new();
        while let Ok(e) = self.rx.try_recv() {
            match e {
                Ts5Event::Open => self.status = TsStatus::Connected,
                Ts5Event::Closed => self.status = TsStatus::Disconnected,
                _ => {}
            }
            out.push(e);
        }
        out
    }
}

#[cfg(test)]
mod tests;
