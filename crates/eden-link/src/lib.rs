//! The game link's composition root: the driver that owns a socket, pumps
//! [`GameSession`] and acts on what it returns.
//!
//! [`GameSession`]: eden_network::game
//!
//! # Why this crate exists at all
//!
//! `eden-network`'s game protocol is sans-IO -- framing, the opcode table,
//! encode, decode, stream, and a phase machine driven by events -- and a
//! driver needs to name two crates at once:
//!
//! - `eden-network`, for the codec and the session machine;
//! - `eden-account`, for `crypto::SessionCiphers`, since `Action::ServerKey`
//!   hands the driver 20 masked bytes and the codec deliberately holds no key.
//!
//! No other crate may name both. `eden-client` names `eden-account` and, by
//! rule, not `eden-network`; `eden-cli` names neither; `eden-network` sits at
//! L2 and cannot name an L3 crate. A carve-out scoped to one module is not
//! expressible in a manifest, so the crate-boundary check could not enforce
//! it; a crate of its own keeps sockets out of `eden-client` mechanically.
//!
//! # What this crate is NOT
//!
//! **Not a client.** It owns transport and cipher state and nothing about the
//! game world. Anything worth calling game state belongs in `eden-client`,
//! which sits above this crate and may name it.
//!
//! **Not a second `eden-store`.** The two share a *transport* and not a
//! *policy*. `eden-store`'s retry budgets and host rotation
//! answer questions a game link does not ask. Both name
//! `eden_network::transport` as peers, and no edge between them exists.
//!
//! **Not a runtime owner.** `eden-cli` builds the `tokio` runtime and this
//! crate takes a cloned `Handle`, the same way `TcpTransport` does. An ambient runtime context does not survive
//! the driver's own thread.
//!
//! # How it is exercised
//!
//! This crate is validated against fixtures; no test connects to a live server.
//!
//! Three mechanisms carry that: a transport double (the transport trait is
//! designed for an implementor outside `eden-network`, and `eden-store` has
//! one), the session's own sans-IO tests, which open no socket, and packet log
//! replay through the real decode path.
//!
//! # The driver
//!
//! [`game::GameLink`] owns the transport, the two RC4 contexts and the pump,
//! and reaches `405 LoadMap` over a transport double with no server. It runs a
//! whole load against `eden_network::game::mock` over real RC4 and feeds
//! [`agent::AgentEvent`]s — the world model's input, shaped like
//! `eden-client`'s `WorldEvent` — through
//! [`game::GameLink::take_agent_events`].
//!
//! **One consumer edge exists: `eden-cli`** (the packet log replay, and
//! [`net`] — the live-dial permit and the TCP transport, re-exported so the
//! composition root never names `eden-network`). Any further edge gains its
//! crate-boundary check row.
//!
//! Where the account link's driver belongs is open: the two connections run the
//! same codec, and this crate is the natural home for both.

pub mod agent;
// The Packet Logger's block list.
pub mod block_list;
pub mod game;
pub mod guild;
pub mod kinds;
pub mod net;
pub mod own_state;
// Message names for GWToolbox's packet logger.
pub mod opcode_names;
// The game server's round-trip times (GWToolbox's Latency
// widget).
pub mod ping;
pub mod transcript;
// `/hom`'s HTTPS GET.
pub mod hom;

/// Loopback peers for other crates' tests (feature `mock-server`): the game
/// server mock and the auth server mock, re-exported so `eden-cli` can test its
/// adapters without naming `eden-network` or `eden-account`. Both are sans-IO
/// or loopback-only and hold synthetic keys.
#[cfg(feature = "mock-server")]
pub mod mock {
    pub use eden_account::mock::MockAuthServer;
    pub use eden_network::game::mock::*;
}
