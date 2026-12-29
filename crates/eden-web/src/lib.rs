//! The async transport for the toolbox features' web services: HTTPS,
//! websockets and local sockets. The approved hosts are listed in [`Policy`];
//! any other host is reachable only through a grant behind its feature's own
//! default-off switch.
//!
//! - [`WebClient::get`], [`WebClient::post`]: HTTPS, `async`, bounded
//!   ([`Limits`]); plain HTTP only for a client built with
//!   [`WebClient::allow_http`] (a server the player names: Kokoro TTS), to
//!   its granted hosts.
//! - [`local_ws::LocalHub`]: a websocket server on 127.0.0.1 only, for
//!   programs on this machine (GWToolbox's `LiveSplit` server).
//! - [`local_tcp::LocalTcp`]: a plain TCP client to 127.0.0.1 only, for a
//!   program on this machine (GWToolbox's Teamspeak 3 `ClientQuery`).
//! - [`WebClient::websocket`]: a secure websocket; [`feed::start`]: a
//!   long-lived one with a heartbeat, GWToolbox's connection rate limit and
//!   a bounded reconnect backoff.
//! - Every call takes the feature's [`Gate`]: closed, it fails with
//!   [`Error::Off`] **before** any name is resolved or socket opened. The
//!   host is checked against the [`Policy`] at the same point. A
//!   [`FeatureSwitch`] turned off drops the tasks spawned under it
//!   ([`WebClient::spawn`]) at once, sockets and all.
//! - The runtime is the composition root's: a [`tokio::runtime::Handle`]
//!   handed in; this crate never builds one.
//! - TLS: `tokio-rustls` over the workspace `rustls` config, certificates
//!   always verified (webpki roots); the crypto backend is
//!   `eden_network::http::provider::backend()`, the workspace's one choice.
//! - The codecs (`http`'s line and field rules, `ws`'s frames and
//!   assembler, [`codec`], [`socketio`]'s Engine.IO v4 / Socket.IO v5
//!   framing and client session), the host gate and the limits are sans-IO.
//!
//! Who may use it: `eden-cli`, the composition root. Features
//! keep their logic sans-IO in `eden-client` and hand bytes back and forth.
//!
//! Eden-original; the protocols are written from RFC 9112 and RFC 6455;
//! [`RateLimiter`] follows GWToolbox's `Utils/RateLimiter.cpp`.

pub mod client;
pub mod codec;
pub mod error;
pub mod feature;
pub mod feed;
pub mod http;
pub mod local_tcp;
pub mod local_ws;
pub mod policy;
pub mod socketio;
pub mod wire;
pub mod ws;

#[cfg(test)]
mod tests;

pub use client::{Limits, LineQueue, LineSender, LineStream, WebClient, WebSocket, line_queue};
pub use error::{Error, Result};
pub use feature::{Backoff, FeatureSwitch, RateLimiter};
pub use feed::{Feed, FeedConfig, FeedEvent};
pub use http::Response;
pub use policy::{Gate, Policy, Url};
pub use ws::Message;
